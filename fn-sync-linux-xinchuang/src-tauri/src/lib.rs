//! 库入口 — Tauri 应用（lib 模式，Tauri v1 适配版 / webkit2gtk-4.0）。
//! v1 迁移原则：业务模块（connect/service/tasks/commands）不动，仅改框架胶水层；
//! 官方前端的 v2 运行时依赖由 official-ui/tauri1-shim.js 桥接。命令与状态在此注册。

pub mod commands;
pub mod connect;
pub mod platform;
pub mod service;
mod single_instance;
pub mod task_manager;
pub mod tasks;
pub mod traffic;

use parking_lot::Mutex as StdMutex;
use serde_json::Value;
use std::sync::Arc;
use task_manager::TaskManager;
use tauri::Manager;

pub const GIT_HASH: &str = env!("GIT_HASH");

/// 持有 tracing 的 WorkerGuard，保证进程退出前日志落盘。
static LOG_GUARD: std::sync::OnceLock<tracing_appender::non_blocking::WorkerGuard> =
    std::sync::OnceLock::new();

/// 退出前停止所有任务，把按需同步的 FUSE 挂载点卸载干净。
///
/// Tauri 1.8 的 `AppHandle::exit()` 实现是 `cleanup_before_exit()` +
/// `std::process::exit()`，**不会触发 `RunEvent::Exit`**，所以把 stop_all 放在
/// RunEvent::Exit 里对“点退出/收到 SIGTERM”无效——挂载点会变成死挂载
/// （目录报“传输端点尚未连接”，重装后首启还会先撞到它）。凡是主动退出都必须走这里。
pub(crate) async fn stop_all_tasks(handle: &tauri::AppHandle) {
    let state = handle.state::<AppState>();
    state.task_manager.lock().await.stop_all().await;
}

/// 立即结束进程。
///
/// 不能直接用 `std::process::exit`：在 UOS 20 / DDE 上，进程退出阶段
/// libayatana-appindicator（以及 WebKit 的 atexit 钩子）会 `abort()`，
/// 表现为每次退出都 SIGABRT + core dump（日志里只剩“正在退出”，
/// 后面的卸载逻辑全部丢失）。`_exit` 跳过 C 运行库的退出处理，代价只是
/// 需要自己给日志留一点落盘时间。
pub(crate) fn exit_now(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stderr().flush();
    // non_blocking 日志由后台线程写出，给它一点时间把最后几条刷出去。
    std::thread::sleep(std::time::Duration::from_millis(150));
    unsafe { libc::_exit(code) }
}

pub struct AppState {
    pub db: sqlx::SqlitePool,
    pub task_manager: tokio::sync::Mutex<TaskManager>,
    pub last_auth_result: StdMutex<Option<Value>>,
    /// 官方登录代理（`async-oauth`）：窗口存活期间持有
    pub oauth_proxy:
        StdMutex<Option<Arc<tokio::sync::Mutex<Option<crate::connect::oauth_proxy::OauthProxy>>>>>,
    pub traffic: crate::traffic::TrafficCounter,
}

impl AppState {
    pub async fn new() -> Result<Self, anyhow::Error> {
        let dir = platform::app_data_dir()?;
        let db = service::database::open_db(&dir.join("database.sqlite")).await?;
        service::database::migrate(&db).await?;
        for key in ["global_upload_speed_limit", "global_download_speed_limit"] {
            if let Some(value) = service::logs::get_system_value(&db, key).await? {
                crate::traffic::set_limit(key, &value);
            }
        }
        service::logs::set_system_value(&db, "auto_update", "0").await?;
        service::logs::check_and_clear_logs(&db).await?;
        // 日志库独立文件（log.sqlite），与官方一致共享 schema
        let log_db = service::database::open_db(&dir.join("log.sqlite")).await?;
        service::database::migrate(&log_db).await?;
        Ok(Self {
            db,
            task_manager: tokio::sync::Mutex::new(TaskManager::new()),
            last_auth_result: StdMutex::new(None),
            oauth_proxy: StdMutex::new(None),
            traffic: crate::traffic::TrafficCounter::new(),
        })
    }
}

pub fn run() {
    #[cfg(target_os = "linux")]
    apply_render_env_defaults();
    if let Some(existing) = crate::single_instance::acquire() {
        // 已有实例在运行：不要启动第二个。
        //
        // 两个实例会让按需同步互相踩踏——第二个抢挂载点失败（os error 17），
        // 更糟的是它可能清理/重建共享缓存，导致第一个实例的文件状态全乱。
        eprintln!("已有实例在运行（PID {existing}），本次启动退出。");
        return;
    }
    tauri::Builder::default()
        .plugin(crate::platform::mdns_plugin::init())
        .manage(crate::platform::mdns_plugin::MdnsPluginState::default())
        // v1 无 tauri-plugin-* 生态（dialog/shell/opener 为 v1 内置 API，
        // 由 official-ui/tauri1-shim.js 翻译；autostart 由 shim 映射到
        // commands::set_autostart_state/get_autostart_state）。
        .on_window_event(|event| {
            // 官方前端语义：主窗口点“关闭”仅隐藏到托盘，应用继续常驻；
            // 真正退出走托盘菜单“退出”或 app_quit 命令（均为 app.exit(0)）。
            // 仅拦截 main 窗口；OAuth/selftest 等其它窗口保持原生关闭行为。
            // v1.8：闭包收 owned GlobalWindowEvent，经 event()/window() getter 访问。
            if let tauri::WindowEvent::CloseRequested { api, .. } = event.event() {
                if event.window().label() == "main" {
                    api.prevent_close();
                    let _ = event.window().hide();
                }
            }
        })
        .setup(|app| {
            // 官方客户端可接受 NAS 自签证书（WebView2: dangerousInsecureTransportProtocol；
            // macOS: 同等策略）。webkit2gtk 上等价做法是设置全局 TLS 错误策略为 Ignore。
            // 必须在任何 webview 创建之前执行。
            #[cfg(target_os = "linux")]
            setup_linux_tls_policy();

            // 主窗口在 setup 之前就已创建，这里补上逐窗口的兼容设置
            // （关闭 WebGL/硬件加速，否则国产显卡上整窗全白）。
            #[cfg(target_os = "linux")]
            if let Some(win) = app.get_window("main") {
                let _ = win.with_webview(|platform| apply_webkit_compat(&platform.inner()));
            }

            // 自检模式：验证 webview 能加载自签证书的 HTTPS 页面。
            // 用法: fn-sync-client --selftest-url https://127.0.0.1:5667/c/oauth
            if let Some(url) = selftest_url() {
                return run_selftest(app, &url);
            }

            // 前端 v2 运行时桥接已由 official-ui/tauri1-shim.js 在页面脚本之前完成
            //（含 js_log 页面异常收集），Rust 侧不再追加 eval。

            let handle = app.handle().clone();
            tauri::async_runtime::block_on(async move {
                let state = AppState::new().await.expect("app state init");
                handle.manage(state);
                tauri::async_runtime::spawn(async move {
                    use tauri::Manager;
                    let state = handle.state::<AppState>();
                    if let Ok(tasks) = service::tasks::get_all_tasks(&state.db).await {
                        // 迁移：给已有的按需任务补写归属标记（旧版本没有标记）。
                        // 数据库里 open_cloud=1 就是权威归属证据，无论目录是否为空都认领；
                        // 目录里的内容随后由挂载层移动到备份后接管，不会丢数据。
                        for task in &tasks {
                            if task.open_cloud != 1 {
                                continue;
                            }
                            let p = std::path::Path::new(&task.pc_path);
                            if crate::tasks::ondemand::ownership::lookup(p).is_some() {
                                continue;
                            }
                            let marker = crate::tasks::ondemand::ownership::Marker::new(
                                task.id,
                                &task.identifier,
                                &task.nas_path,
                            );
                            if let Err(e) =
                                crate::tasks::ondemand::ownership::register(p, &marker)
                            {
                                tracing::warn!(task_id = task.id, error = %e, "backfill on-demand marker failed");
                            }
                        }
                        for task in tasks {
                            if task.status == tasks::actor::status::PAUSED { continue; }
                            if let Ok(Some(acc)) = service::nas_account::get_nas_account_by_id(&state.db, task.nas_acc_id).await {
                                if let Err(e) = state.task_manager.lock().await.start_task(&state.db, task.id, &acc).await {
                                    tracing::warn!(task_id=task.id,error=%e,"saved task restore failed");
                                    let _ = service::tasks::update_task_status(&state.db,task.id,tasks::actor::status::FAILED).await;
                                }
                            }
                        }
                    }
                    let mut interval=tokio::time::interval(std::time::Duration::from_secs(60));
                    loop {
                        interval.tick().await;
                        if let Err(error)=service::logs::check_and_clear_logs(&state.db).await {
                            tracing::warn!(error=%error,"log retention maintenance failed");
                        }
                    }
                });
            });
            // 卸载/升级时 dpkg 的 prerm 会发 SIGTERM；Ctrl-C 发 SIGINT。
            // 两者都走正常退出路径（RunEvent::Exit → stop_all），卸载所有按需挂载点，
            // 避免留下“Transport endpoint is not connected”的死挂载。
            #[cfg(unix)]
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    use tokio::signal::unix::{signal, SignalKind};
                    let (Ok(mut sigterm), Ok(mut sigint)) = (
                        signal(SignalKind::terminate()),
                        signal(SignalKind::interrupt()),
                    ) else {
                        return;
                    };
                    tokio::select! {
                        _ = sigterm.recv() => {},
                        _ = sigint.recv() => {},
                    }
                    tracing::info!("termination signal received; shutting down");
                    crate::stop_all_tasks(&handle).await;
                    tracing::info!("all tasks stopped; exiting");
                    crate::exit_now(0);
                });
            }
            setup_tray(&app.handle())?;
            // 文件日志（应用数据目录/logs/fn-sync.log）
            // 注意：WorkerGuard 必须存活到进程结束，否则缓冲日志永不落盘。
            if let Ok(log_dir) = platform::app_log_dir() {
                let file_appender = tracing_appender::rolling::daily(&log_dir, "fn-sync.log");
                let (writer, guard) = tracing_appender::non_blocking(file_appender);
                // 先尝试初始化（tauri 可能已设置 subscriber）；无论成败都保住 guard
                let installed = tracing_subscriber::fmt()
                    .with_writer(writer)
                    .with_env_filter(
                        tracing_subscriber::EnvFilter::try_from_default_env()
                            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
                    )
                    .try_init()
                    .is_ok();
                if !installed {
                    eprintln!("warning: tracing subscriber already set; file logging disabled");
                }
                if LOG_GUARD.set(guard).is_err() {
                    eprintln!("warning: log guard already stored");
                }
            }
            // 网络监控：默认路由变化 → 提示任务重连（官方 network_restart 语义）
            tauri::async_runtime::spawn(async {
                platform::spawn_network_monitor(|| {
                    tracing::info!("network route changed, tasks will reconnect");
                })
                .await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // accounts
            commands::add_nas_account,
            commands::get_all_nas_accounts,
            commands::get_nas_account_by_id,
            commands::get_nas_account_by_nas_id,
            commands::get_nas_account_by_address_and_username,
            commands::update_nas_account_by_auth,
            commands::update_nas_conn_type_by_id,
            commands::update_nas_account_password,
            commands::delete_nas_account,
            // tasks
            commands::add_task,
            commands::get_all_tasks,
            commands::get_task_by_id,
            commands::get_task_count,
            commands::get_next_task_id,
            commands::update_task,
            commands::update_task_status,
            commands::delete_task,
            commands::pause_task,
            commands::resume_task,
            commands::reload_task,
            commands::get_task_status_summary,
            commands::get_global_tasks_status,
            commands::get_filter_rule_by_task_id,
            commands::save_folder_filter_paths,
            commands::get_folder_filter_paths,
            commands::validate_app_name,
            // logs
            commands::query_logs,
            commands::get_logs_by_size,
            commands::clear_all_logs,
            commands::get_extended_logs,
            commands::get_completed_items,
            // system
            commands::get_all_system_table,
            commands::update_system_table,
            commands::get_app_log_dir,
            commands::export_log_file,
            commands::get_git_hash,
            commands::get_app_version,
            commands::get_device_id,
            commands::get_own_pid,
            commands::app_quit,
            commands::app_restart,
            commands::set_autostart_state,
            commands::get_autostart_state,
            commands::is_webview_debug,
            commands::get_traffic_query,
            // nas connect
            commands::connect_nas,
            commands::check_trim_address,
            commands::query_nas_os_edition,
            commands::create_nas_client,
            commands::delete_nas_client,
            commands::send_message_from_connection_id,
            commands::get_addr_type,
            commands::validate_task_nas_dir_exists,
            commands::is_path_sync_root_command,
            commands::is_external_device_path,
            commands::cmd_set_first_login_state,
            commands::open_oauth_window,
            commands::put_auth_result,
            commands::login_nas,
            // 官方前端所需的其余命令
            commands::add_file_domain,
            commands::add_log,
            commands::check_oauth_security_code,
            commands::clear_all_data_by_task_id,
            commands::close_oauth_window,
            commands::cmd_get_folder_layer,
            commands::cmd_get_folder_layer_with_params,
            commands::cmd_get_folder_list,
            commands::cmd_get_folder_list_with_params,
            commands::delete_folder_filter_file,
            commands::delete_temp_conn,
            commands::edit_open_cloud,
            commands::get_encrypt_data,
            commands::get_macos_cloud_pc_path,
            commands::get_nodes_with_null_field,
            commands::get_tasks_id_and_status_by_nas_acc_id,
            commands::list_file_domains,
            commands::network_restart,
            commands::open_browser,
            commands::open_window,
            commands::remove_file_domain,
            commands::remove_tasks_from_map,
            commands::renew_task,
            commands::reveal_item_in_dir,
            commands::send_message_from_temp_conn,
            commands::set_sync_sdk_locale,
            commands::mdns_browse_many,
            commands::mdns_stop_browse,
            commands::js_log,
            commands::connect_nas_by_auth,
            // mdns
            commands::mdns_discover_devices,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app_handle, event| {
            // 进程退出前停掉所有任务：按需同步挂载点必须卸载，
            // 否则留下死挂载点（后续访问报 Transport endpoint is not connected）。
            if let tauri::RunEvent::Exit = event {
                use tauri::Manager;
                let state = app_handle.state::<AppState>();
                let _ = tauri::async_runtime::block_on(async {
                    state.task_manager.lock().await.stop_all().await;
                });
            }
        });
}

/// 国产化系统的渲染兼容默认值（用户显式设置的环境变量优先）：
///
/// 1. `WEBKIT_DISABLE_COMPOSITING_MODE=1`（**始终**设置）：
///    - Wayland：Mesa 20 + WebKitGTK 2.38 常建不出 EGL 上下文
///      （日志 `Cannot create EGL context: invalid display`），窗口全白；
///    - X11 + 国产显卡：X 服务器没有 GLX fbConfig（Xorg 日志只有
///      `AIGLX: Indirect GLX is not supported`），WebKit 的 Web 进程建
///      GL 表面时被 X 服务器回 BadValue，GTK 直接 abort，窗口全白
///      （实测 麒麟 V10 SP1 + Innosilicon Fantasy II-M / innogpu 驱动）。
///    这个变量是**进程级**的（libwebkit2gtk 在创建 Web 进程前读取），
///    所以必须在这里设置——逐窗口的 `HardwareAccelerationPolicy::Never`
///    只能在 webview 创建后生效，来不及阻止主窗口的 Web 进程启动。
///    退回 CPU 绘制对本应用的轻量界面无感。
/// 2. `GDK_BACKEND=x11`：麒麟 V10 SP1 的 kwin_wayland 不实现 xdg-decoration，
///    会忽略 Tauri 的 `decorations:false` 另画一条系统标题栏，与前端自绘标题栏叠加
///    成“双标题栏”。存在 Xwayland（DISPLAY 可用）时改走 X11 后端，
///    X11 下 `decorations:false` 通过 _MOTIF_WM_HINTS 生效（134 实测）。
#[cfg(target_os = "linux")]
fn apply_render_env_defaults() {
    if std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_none() {
        std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    }
    // 只在 Wayland 会话里改 GDK 后端；纯 X11 会话本来就无需处理。
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var_os("GDK_BACKEND").is_none()
        && std::env::var_os("DISPLAY").is_some()
    {
        // 没有 DISPLAY 说明 Xwayland 不可用，只能留在 Wayland。
        std::env::set_var("GDK_BACKEND", "x11");
    }
}

fn setup_tray(app: &tauri::AppHandle) -> Result<(), tauri::Error> {
    use tauri::{Manager, SystemTray, SystemTrayEvent, SystemTrayMenu};

    // v1.8 无 include_image 宏：托盘图标用 Icon::File 按候选路径定位
    //（开发态 cwd=src-tauri；deb 安装版由 cargo-deb 装到 /usr/share/icons/hicolor）。
    let tray_icon = ["icons/tray.png",
        "/usr/share/icons/hicolor/128x128/apps/fn-sync-client.png",
        "/usr/share/icons/hicolor/512x512/apps/fn-sync-client.png"]
        .iter()
        .find(|p| std::path::Path::new(p).is_file())
        .map(|p| tauri::Icon::File(std::path::PathBuf::from(*p)));
    let mut tray = SystemTray::new();
    if let Some(icon) = tray_icon {
        tray = tray.with_icon(icon);
    }
    let tray_menu = SystemTrayMenu::new()
        .add_item(tauri::CustomMenuItem::new("show", "打开飞牛同步"))
        .add_item(tauri::CustomMenuItem::new("quit", "退出"));
    // v1.8：on_event 闭包无 app 参数，捕获 clone 的 handle
    let handle = app.clone();
    let _tray = tray
        .with_menu(tray_menu)
        .with_tooltip("飞牛同步")
        .on_event(move |event| match event {
            SystemTrayEvent::MenuItemClick { id, .. } => match id.as_str() {
                "show" => {
                    if let Some(win) = handle.get_window("main") {
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                }
                "quit" => {
                    // 托盘事件是同步回调，卸载挂载点需要 await，所以丢到异步任务里。
                    // 不能直接用 handle.exit(0)：它不触发 RunEvent::Exit，
                    // 按需挂载会变成死挂载。
                    let h = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        crate::stop_all_tasks(&h).await;
                        crate::exit_now(0);
                    });
                }
                _ => {}
            },
            _ => {}
        })
        .build(app)?;
    Ok(())
}

/// 将 webkit2gtk 全局 WebContext 的 TLS 错误策略设为 Ignore。
/// 等价于官方客户端的 is_insecure_tls / dangerousInsecureTransportProtocol：
/// fnOS NAS 默认使用自签证书，校验失败会导致 OAuth 页与文件传输不可用。
#[cfg(target_os = "linux")]
#[allow(deprecated)] // set_tls_errors_policy 自 2.32 标记 deprecated，但在 4.1 上仍有效且是全局策略的唯一入口
fn setup_linux_tls_policy() {
    use webkit2gtk::{TLSErrorsPolicy, WebContextExt};
    if let Some(ctx) = webkit2gtk::WebContext::default() {
        ctx.set_tls_errors_policy(TLSErrorsPolicy::Ignore);
        eprintln!(
            "[tls] webkit2gtk TLS errors policy set to Ignore (self-signed NAS certificates)"
        );
    } else {
        eprintln!("[tls] warning: default WebContext unavailable, TLS policy unchanged");
    }
}

/// 每个 webview 单独应用一遍的 WebKit 兼容设置（自签证书 + 关闭硬件加速）。
///
/// 为什么必须逐个窗口设置：Tauri v1 给每个窗口建了独立的 WebContext，
/// 全局 `WebContext::default()` 上的策略覆盖不到后来的 OAuth 窗口。
///
/// 为什么要关硬件加速：国产显卡（实测 麒麟 V10 + Innosilicon Fantasy II-M，
/// X 驱动 innogpu）的 X 服务器不提供任何 GLX fbConfig（Xorg 日志仅有
/// `AIGLX: Indirect GLX is not supported`）。WebKit 建 WebGL 上下文时调
/// `glXCreatePbuffer`，X 服务器回 BadValue，GTK 的 X 错误处理直接 abort
/// 掉 Web 进程——
///   · 主窗口：整窗全白；
///   · 登录授权窗（NAS 登录页带 WebGL 动效）：卡在“加载中”，随后窗口空白。
/// WebKit 2.38 只有关合成的 `WEBKIT_DISABLE_COMPOSITING_MODE`，没有关 WebGL
/// 的环境变量，所以只能在设置里关。本应用的界面和 NAS 登录页都不需要 WebGL。
#[cfg(target_os = "linux")]
pub(crate) fn apply_webkit_compat(webview: &webkit2gtk::WebView) {
    use webkit2gtk::{
        HardwareAccelerationPolicy, SettingsExt as _, TLSErrorsPolicy, WebContextExt as _,
        WebViewExt as _,
    };
    if let Some(ctx) = webview.web_context() {
        #[allow(deprecated)]
        ctx.set_tls_errors_policy(TLSErrorsPolicy::Ignore);
    }
    if let Some(settings) = webview.settings() {
        settings.set_enable_webgl(false);
        settings.set_enable_accelerated_2d_canvas(false);
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    }
}

/// 解析 --selftest-url 参数。
fn selftest_url() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--selftest-url" {
            return args.next();
        }
        if let Some(v) = a.strip_prefix("--selftest-url=") {
            return Some(v.to_string());
        }
    }
    None
}

/// 自检：创建隐藏 webview 加载 URL，成功则退出 0，失败/超时退出 1。
/// 用于在无 GUI 交互能力的环境下验证 TLS 策略是否真的让自签证书页面可加载。
/// v1 无 on_page_load，改用 webkit2gtk 原生 load-changed 信号（等价 Finished 时机）。
fn run_selftest(app: &tauri::App, url: &str) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::WindowUrl;

    let target = WindowUrl::External(url::Url::parse(url)?);
    let win = tauri::WindowBuilder::new(app, "selftest", target)
        .title("selftest")
        .visible(false)
        .inner_size(400.0, 300.0)
        .build()?;

    // 与 OAuth 窗口一致：自签证书豁免 + 关闭硬件加速（国产显卡 GLX 不可用）
    #[cfg(target_os = "linux")]
    {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;
        use webkit2gtk::{LoadEvent, TLSErrorsPolicy, WebContextExt as _, WebViewExt as _};
        let retries = Arc::new(AtomicU32::new(0));
        let _ = win.with_webview(move |platform| {
            let webview = platform.inner();
            apply_webkit_compat(&webview);
            webview.connect_load_changed(move |_wv, event| {
                if event == LoadEvent::Finished {
                    println!(
                        "SELFTEST_OK {}",
                        _wv.uri().map(|u| u.to_string()).unwrap_or_default()
                    );
                    std::process::exit(0);
                }
            });
            webview.connect_load_failed_with_tls_errors(move |webview, uri, cert, errs| {
                let n = retries.fetch_add(1, Ordering::SeqCst);
                let host = url::Url::parse(uri)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned))
                    .unwrap_or_default();
                eprintln!(
                    "SELFTEST_TLS_RETRY attempt={} uri={} host={} errs={:?}",
                    n + 1,
                    uri,
                    host,
                    errs
                );
                if n >= 3 {
                    eprintln!("SELFTEST_FAIL tls after 3 retries: {uri}");
                    std::process::exit(1);
                }
                if let Some(ctx) = webview.web_context() {
                    #[allow(deprecated)]
                    ctx.set_tls_errors_policy(TLSErrorsPolicy::Ignore);
                    ctx.allow_tls_certificate_for_host(cert, &host);
                }
                webview.reload();
                true
            });
        });
    }

    // 15 秒超时保护
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(15));
        eprintln!("SELFTEST_FAIL timeout loading url");
        std::process::exit(1);
    });
    Ok(())
}

/// 诊断：对真实 NAS 执行 登录 → 上传 → 下载 → 校验。
/// 成功打印 SELFTEST_OK 并返回 0。
pub async fn selftest_nas(addr: &str, user: &str, pass: &str) -> i32 {
    use connect::nas_client::{NasClient, NasConnConfig};

    let address = if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:5667")
    };
    let config = NasConnConfig {
        address: address.clone(),
        user: user.to_string(),
        password: pass.to_string(),
        device_name: "PcSync".into(),
        verify_tls: false,
    };

    println!("[1/5] 连接并登录 {address} ...");
    let client = match NasClient::connect(config).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SELFTEST_FAIL login: {e}");
            return 1;
        }
    };
    let uid = *client.uid.read();
    println!("      登录成功 uid={uid}");

    println!("[2/5] 读取卷列表 ...");
    match client.ls_dir().await {
        Ok(v) => println!(
            "      卷: {:?}",
            v.iter().map(|e| e.name.clone()).collect::<Vec<_>>()
        ),
        Err(e) => {
            eprintln!("SELFTEST_FAIL lsDir: {e}");
            return 1;
        }
    }

    // 找一个可写目录：优先 vol2/1000/下载/test
    let remote_dir = "vol2/1000/下载/test";
    let name = format!("rust-selftest-{}.txt", chrono::Utc::now().timestamp());
    let remote = format!("{remote_dir}/{name}");
    let payload = format!("hello from rust client @ {}", chrono::Utc::now()).into_bytes();

    println!("[3/5] 上传 {} ({} 字节)", remote, payload.len());
    if let Err(e) = client.upload(&remote, payload.clone(), None).await {
        eprintln!("SELFTEST_FAIL upload: {e}");
        return 1;
    }

    println!("[4/5] 下载回读 ...");
    let back = match client.download(&remote).await {
        Ok(b) => b,
        Err(e) => {
            eprintln!("SELFTEST_FAIL download: {e}");
            return 1;
        }
    };

    println!("[5/5] 校验内容 {} 字节", back.len());
    if back != payload {
        eprintln!(
            "SELFTEST_FAIL content mismatch: got {} want {}",
            String::from_utf8_lossy(&back),
            String::from_utf8_lossy(&payload)
        );
        let _ = client.remove(vec![remote]).await;
        return 1;
    }

    let _ = client.remove(vec![remote.clone()]).await;
    println!("SELFTEST_OK {remote} roundtrip verified");
    0
}

/// 诊断：验证真实同步引擎 —— 本地目录与 NAS 目录双向同步。
/// 成功打印 SELFTEST_SYNC_OK。
pub async fn selftest_sync(addr: &str, user: &str, pass: &str) -> i32 {
    use connect::nas_client::{NasClient, NasConnConfig};
    use std::path::PathBuf;
    use tasks::file_filter::FileFilter;
    use tasks::watch::LocalWatcher;
    use tokio::sync::mpsc;

    let address = if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:5667")
    };
    let config = NasConnConfig {
        address: address.clone(),
        user: user.to_string(),
        password: pass.to_string(),
        device_name: "PcSync".into(),
        verify_tls: false,
    };

    let ts = chrono::Utc::now().timestamp();
    let nas_dir = format!("vol2/1000/下载/fnsync-e2e-{ts}");
    let local_dir = PathBuf::from(format!("/tmp/fnsync-e2e-{ts}"));

    println!("[1/6] 登录 ...");
    let nas = match NasClient::connect(config).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SELFTEST_SYNC_FAIL login: {e}");
            return 1;
        }
    };
    println!("      uid={}", *nas.uid.read());

    println!("[2/6] 建 NAS 目录 {nas_dir}");
    if let Err(e) = nas.mkdir(&nas_dir).await {
        eprintln!("SELFTEST_SYNC_FAIL mkdir: {e}");
        return 1;
    }
    std::fs::create_dir_all(&local_dir).ok();

    // 构造一个最小 Task（直接驱动 actor）
    let task = crate::service::tasks::Task {
        id: 0,
        nas_acc_id: 0,
        name: format!("e2e-{ts}"),
        address: address.clone(),
        conn_type: "ip".into(),
        uuid: ts.to_string(),
        identifier: format!("e2e-{ts}"),
        mode: "bisynchronous".into(),
        nas_path: nas_dir.clone(),
        pc_path: local_dir.to_string_lossy().to_string(),
        status: 2,
        is_init_sync: 0,
        open_cloud: 0,
        created_at: 0,
        updated_at: 0,
    };

    let db_path = std::path::PathBuf::from(format!("/tmp/fnsync-e2e-{ts}.db"));
    let pool = match crate::service::database::open_db(&db_path).await {
        Ok(p) => match crate::service::database::migrate(&p).await {
            Ok(()) => p,
            Err(e) => {
                eprintln!("SELFTEST_SYNC_FAIL migrate: {e}");
                return 1;
            }
        },
        Err(e) => {
            eprintln!("SELFTEST_SYNC_FAIL db: {e}");
            return 1;
        }
    };
    let filter = FileFilter::from_db(None);
    let (local_tx, local_rx) = mpsc::channel(256);
    let watcher = match LocalWatcher::start(local_dir.clone(), filter.clone(), local_tx) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("SELFTEST_SYNC_FAIL watcher: {e}");
            return 1;
        }
    };
    let actor = match crate::tasks::actor::TaskActor::new(task, nas.clone(), pool, filter) {
        Ok(a) => std::sync::Arc::new(a),
        Err(e) => {
            eprintln!("SELFTEST_SYNC_FAIL actor: {e}");
            return 1;
        }
    };
    let handle = tokio::spawn(actor.run(local_rx, watcher));

    println!("[3/6] 本地写文件 → 等待上传");
    std::fs::write(
        local_dir.join("from-linux.txt"),
        b"uploaded by linux client\n",
    )
    .ok();
    tokio::time::sleep(std::time::Duration::from_secs(12)).await;

    let listed = nas.ls(&nas_dir).await.unwrap_or_default();
    let names: Vec<String> = listed.iter().map(|e| e.name.clone()).collect();
    println!("      NAS 目录内容: {names:?}");
    if !names.iter().any(|n| n == "from-linux.txt") {
        eprintln!("SELFTEST_SYNC_FAIL upload not observed");
        handle.abort();
        let _ = nas.remove(vec![nas_dir.clone()]).await;
        return 1;
    }

    println!("[4/6] NAS 写文件 → 等待下载");
    let payload = b"downloaded by linux client\n".to_vec();
    if let Err(e) = nas
        .upload(&format!("{nas_dir}/from-nas.txt"), payload.clone(), None)
        .await
    {
        eprintln!("SELFTEST_SYNC_FAIL seed upload: {e}");
        handle.abort();
        return 1;
    }
    let target = local_dir.join("from-nas.txt");
    let mut ok = false;
    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if let Ok(b) = std::fs::read(&target) {
            if b == payload {
                ok = true;
                break;
            }
        }
    }

    println!("[5/6] 校验双向同步");
    handle.abort();
    let _ = nas.remove(vec![nas_dir.clone()]).await;
    let _ = std::fs::remove_dir_all(&local_dir);

    if ok {
        println!("SELFTEST_SYNC_OK 双向同步验证通过");
        0
    } else {
        eprintln!(
            "SELFTEST_SYNC_FAIL download not observed at {}",
            target.display()
        );
        1
    }
}

/// 诊断：验证按需同步（FUSE 挂载 + 真实 NAS）。
/// 流程：登录 → 建目录/种子文件 → 挂载 → 读挂载点（按需下载）→ 写挂载点（异步上传）
///       → 删除挂载点文件（删除传播）→ 卸载清理。
/// 成功打印 SELFTEST_ONDEMAND_OK。
pub async fn selftest_ondemand(addr: &str, user: &str, pass: &str) -> i32 {
    use connect::nas_client::{NasClient, NasConnConfig};

    let address = if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:5667")
    };
    let config = NasConnConfig {
        address: address.clone(),
        user: user.to_string(),
        password: pass.to_string(),
        device_name: "PcSync".into(),
        verify_tls: false,
    };

    println!("[1/6] 登录 ...");
    let nas = match NasClient::connect(config).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL login: {e}");
            return 1;
        }
    };
    println!("      uid={}", *nas.uid.read());
    run_ondemand_scenario(nas).await
}

/// 全链路自检：创建 → 删除 → 重建（真实 NAS、真实 FUSE、真实数据库函数）。
///
/// 为什么需要它：本变体（Tauri v1）没有 `tauri::test` 的 mock runtime，
/// `ipc_tests` 无法编译，界面之外就只剩手工点击可以验证。这个模式把
/// `service::tasks::add_task/delete_task` + `TaskManager::start_task/stop_task`
/// 按 `commands::add_task` 的顺序串起来（也就是界面点“创建/删除”时走的同一批函数），
/// 让脚本能在装机后自动回归这三条历史缺陷：
///   ① 创建按需任务必须立即挂载（曾经只写库、不启动，界面一直显示“同步中”）；
///   ② 删任务必须卸载，且**保留**归属标记；
///   ③ 目录里留有文件时重建必须接管并移到 `.fnsync-leftover-*`，而不是
///      “请新建空文件夹”（标记被清掉后无法认出自己的目录）。
///
/// 用真实数据库的**副本**跑，结束时不改动用户任务；临时挂载点与临时 NAS 目录
/// 会清理掉。需要本机已保存过一次 NAS 登录（与 `--selftest-ondemand-saved` 一致）。
pub async fn selftest_lifecycle() -> i32 {
    use service::nas_account::get_all_nas_accounts;
    use service::tasks::{self as task_svc, TaskCreate};

    // 整个自检跑在隔离的数据目录里：按需缓存是**按 task id** 存放的
    // （app_data_dir/ondemand/<id>），若复用真实目录，复制来的库会与真实
    // 任务撞同一个 id，读到上一轮遗留的缓存内容。隔离后每次都是全新缓存。
    // 注意：必须在任何 app_data_dir() 调用之前设置。
    let ts = chrono::Utc::now().timestamp();
    let work = std::path::PathBuf::from(format!("/tmp/fnsync-lifecycle-{ts}"));
    let work_data = work.join("data");
    let real_data = match platform::app_data_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("SELFTEST_LIFECYCLE_FAIL app data dir: {e}");
            return 1;
        }
    };
    let src_db = real_data.join("database.sqlite");
    if let Err(e) = std::fs::create_dir_all(&work_data) {
        eprintln!("SELFTEST_LIFECYCLE_FAIL mkdir work: {e}");
        return 1;
    }
    let work_db = work_data.join("database.sqlite");
    if let Err(e) = std::fs::copy(&src_db, &work_db) {
        eprintln!("SELFTEST_LIFECYCLE_FAIL copy db: {e}");
        return 1;
    }
    // device_id 一起带过去：会话恢复/上传可能用到。
    let _ = std::fs::copy(
        real_data.join("device_id"),
        work_data.join("device_id"),
    );
    std::env::set_var("FN_SYNC_APP_DATA_DIR", &work_data);

    let mnt = work.join("mnt");
    let nas_dir = format!("vol2/1000/下载/fnsync-lc-{ts}");
    let db = match service::database::open_db(&work_db).await {
        Ok(db) => db,
        Err(e) => {
            eprintln!("SELFTEST_LIFECYCLE_FAIL open db: {e}");
            return 1;
        }
    };
    if let Err(e) = service::database::migrate(&db).await {
        eprintln!("SELFTEST_LIFECYCLE_FAIL migrate: {e}");
        return 1;
    }
    let accounts = match get_all_nas_accounts(&db).await {
        Ok(a) => a,
        Err(e) => {
            eprintln!("SELFTEST_LIFECYCLE_FAIL list accounts: {e}");
            return 1;
        }
    };
    let Some(acc) = accounts.into_iter().next() else {
        eprintln!("SELFTEST_LIFECYCLE_FAIL no saved NAS account; sign in once first");
        return 1;
    };
    let manager = TaskManager::new();
    let nas = match manager.account_client(&db, &acc).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SELFTEST_LIFECYCLE_FAIL restore session: {e}");
            return 1;
        }
    };

    // 真实的远端种子文件，用来确认挂载后能看到 NAS 内容（而不是空挂载）。
    let seed = format!("lifecycle-seed-{ts}");
    let mut code = 1;
    macro_rules! fail {
        ($($arg:tt)*) => {{
            eprintln!("SELFTEST_LIFECYCLE_FAIL {}", format!($($arg)*));
            code = 1;
        }};
    }
    loop {
        println!("[1/6] 建 NAS 目录 {nas_dir} + 种子文件");
        if let Err(e) = nas.mkdir(&nas_dir).await {
            fail!("mkdir: {e}");
            break;
        }
        if let Err(e) = nas
            .upload(
                &format!("{nas_dir}/seed.txt"),
                seed.clone().into_bytes(),
                None,
            )
            .await
        {
            fail!("seed upload: {e}");
            break;
        }

        let create = |id_suffix: &str| TaskCreate {
            name: format!("lifecycle-{id_suffix}-{ts}"),
            address: acc.address.clone(),
            conn_type: acc.conn_type.clone(),
            uuid: String::new(),
            identifier: format!("tieren.SyncFile-{}-{}", acc.username, acc.address),
            mode: "bisynchronous".to_string(),
            nas_path: nas_dir.clone(),
            pc_path: mnt.to_string_lossy().to_string(),
            status: 0,
            nas_acc_id: acc.id,
            is_init_sync: 0,
            filter_rule: None,
            open_cloud: 1,
        };

        println!("[2/6] ① 创建按需任务并启动（应挂载成功）");
        let id = match task_svc::add_task(&db, &create("a")).await {
            Ok(id) => id,
            Err(e) => {
                fail!("add_task: {e}");
                break;
            }
        };
        // commands::add_task 对 open_cloud=1 会立刻 start_task，这里照做。
        if let Err(e) = manager.start_task(&db, id, &acc).await {
            fail!("start_task: {e}");
            break;
        }
        let mut mounted = false;
        for _ in 0..80 {
            if crate::tasks::ondemand::is_fuse_mount(&mnt) {
                mounted = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        if !mounted {
            fail!("创建后未挂载（{}）", mnt.display());
            break;
        }
        let read_back = std::fs::read_to_string(mnt.join("seed.txt")).unwrap_or_default();
        if read_back.trim() != seed {
            fail!("挂载点读不到 NAS 种子文件（读到 {:?}）", read_back);
            break;
        }
        println!("      ① 创建即挂载 OK（读到 seed.txt）");

        println!("[3/6] ② 删除任务（应卸载且保留归属标记）");
        if let Err(e) = manager.stop_task(id).await {
            fail!("stop_task: {e}");
            break;
        }
        if crate::tasks::ondemand::is_fuse_mount(&mnt) {
            fail!("删除前卸载失败，挂载仍在");
            break;
        }
        if let Err(e) = task_svc::delete_task(&db, id).await {
            fail!("delete_task: {e}");
            break;
        }
        if crate::tasks::ondemand::ownership::lookup(&mnt).is_none() {
            fail!("删除任务后归属标记被清掉（会导致重建被拒）");
            break;
        }
        println!("      ② 删除后已卸载、标记保留 OK");

        println!("[4/6] ③ 目录里留文件后重建（应接管并移到备份）");
        if let Err(e) = std::fs::write(mnt.join("遗留.txt"), b"leftover-data\n") {
            fail!("写遗留文件: {e}");
            break;
        }
        let id2 = match task_svc::add_task(&db, &create("b")).await {
            Ok(id) => id,
            Err(e) => {
                fail!("重建 add_task: {e}");
                break;
            }
        };
        if let Err(e) = manager.start_task(&db, id2, &acc).await {
            fail!("重建 start_task: {e}");
            break;
        }
        let mut mounted = false;
        for _ in 0..80 {
            if crate::tasks::ondemand::is_fuse_mount(&mnt) {
                mounted = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        if !mounted {
            fail!("重建后未挂载");
            break;
        }
        // 备份目录名是「挂载点.fnsync-leftover-<时间戳>」，位于挂载点的父目录。
        let parent = mnt.parent().unwrap_or(std::path::Path::new("/tmp"));
        let backup = std::fs::read_dir(parent).ok().and_then(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .find(|p| {
                    p.to_string_lossy()
                        .contains(".fnsync-leftover-")
                })
        });
        let Some(backup) = backup else {
            fail!("重建后没生成 .fnsync-leftover-* 备份");
            break;
        };
        let moved = std::fs::read_to_string(backup.join("遗留.txt")).unwrap_or_default();
        if moved.trim() != "leftover-data" {
            fail!("备份目录里遗留文件内容不对（{:?}）", moved);
            break;
        }
        println!(
            "      ③ 重建接管遗留文件 OK（备份 {}）",
            backup.file_name().unwrap_or_default().to_string_lossy()
        );

        println!("[5/6] ④ 收尾卸载");
        manager.stop_all().await;
        let _ = manager.stop_task(id2).await;
        let _ = task_svc::delete_task(&db, id2).await;
        code = 0;
        break;
    }

    // 收尾：清掉远端测试目录与本地临时目录（备份也在临时目录里）。
    // 顺序很关键：unregister 会打开隔离数据目录里的归属注册表（会重新建目录），
    // 必须在删目录之前调用，否则 /tmp 下会留下一个空的 fnsync-lifecycle-*。
    let _ = nas.remove(vec![nas_dir.clone()]).await;
    manager.stop_all().await;
    let _ = crate::tasks::ondemand::ownership::unregister(&mnt);
    // 挂载线程退出时可能还会碰一次归属注册表，删目录重试几次更稳。
    for _ in 0..5 {
        if std::fs::remove_dir_all(&work).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }

    if code == 0 {
        println!("SELFTEST_LIFECYCLE_OK 创建/删除/重建全链路通过");
    }
    code
}

/// 诊断：用本地已保存的 NAS 会话（OAuth 凭据 / longToken）验证按需同步，
/// 不需要用户密码。用于安装后验证。
pub async fn selftest_ondemand_saved() -> i32 {
    use service::nas_account::get_all_nas_accounts;
    use task_manager::TaskManager;

    let db = match service::database::open_db(
        &platform::app_data_dir().unwrap().join("database.sqlite"),
    )
    .await
    {
        Ok(db) => db,
        Err(e) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL open db: {e}");
            return 1;
        }
    };
    let accounts = match get_all_nas_accounts(&db).await {
        Ok(a) => a,
        Err(e) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL list accounts: {e}");
            return 1;
        }
    };
    let Some(acc) = accounts.into_iter().next() else {
        eprintln!("SELFTEST_ONDEMAND_FAIL no saved NAS account; sign in once first");
        return 1;
    };
    println!("[1/6] 用已保存会话连接 {} ({})", acc.nas_name, acc.address);
    let nas = match TaskManager::new().account_client(&db, &acc).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL restore session: {e}");
            return 1;
        }
    };
    println!("      uid={}", *nas.uid.read());
    run_ondemand_scenario(nas).await
}

/// 诊断：验证按需挂载在 **会话被服务端作废后能自动重连**（真实 NAS）。
///
/// 复现真实故障：挂载后另开一个同账号连接，把挂载自己的会话踢掉
/// （fnOS 只保留最新会话），再读取一个尚未缓存的文件。
/// 修复前这里会永久卡死；修复后应重建会话并成功读取。
pub async fn selftest_ondemand_reconnect() -> i32 {
    use service::nas_account::get_all_nas_accounts;
    use std::sync::Arc;
    use tasks::file_filter::FileFilter;
    use tasks::ondemand::remote::{
        ReconnectingRemote, RemoteOps, RemoteSession, SessionConnector,
    };
    use tasks::ondemand::{OnDemandConfig, OnDemandMount};

    let db = match service::database::open_db(
        &platform::app_data_dir().unwrap().join("database.sqlite"),
    )
    .await
    {
        Ok(db) => db,
        Err(e) => {
            eprintln!("SELFTEST_RECONNECT_FAIL open db: {e}");
            return 1;
        }
    };
    let Some(acc) = get_all_nas_accounts(&db)
        .await
        .ok()
        .and_then(|a| a.into_iter().next())
    else {
        eprintln!("SELFTEST_RECONNECT_FAIL no saved account");
        return 1;
    };

    println!("[1/6] 建立初始会话 {} ({})", acc.nas_name, acc.address);
    let first = match task_manager::open_account_client(&db, &acc).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SELFTEST_RECONNECT_FAIL connect: {e}");
            return 1;
        }
    };

    let db_c = db.clone();
    let acc_c = acc.clone();
    let connector: SessionConnector = Arc::new(move || {
        let db = db_c.clone();
        let acc = acc_c.clone();
        Box::pin(async move {
            let latest = crate::service::nas_account::get_nas_account_by_id(&db, acc.id)
                .await?
                .unwrap_or(acc);
            let client = crate::task_manager::open_account_client(&db, &latest).await?;
            let session: Arc<dyn RemoteSession> = client;
            Ok(session)
        })
    });
    let remote = ReconnectingRemote::new(Some(first as Arc<dyn RemoteSession>), connector);

    let ts = chrono::Utc::now().timestamp();
    let nas_dir = format!("vol2/1000/下载/fnsync-rc-{ts}");
    let mount_dir = std::path::PathBuf::from(format!("/tmp/fnsync-rc-{ts}/mnt"));
    let cache_root = std::path::PathBuf::from(format!("/tmp/fnsync-rc-{ts}/cache"));

    println!("[2/6] 建远端目录与两个种子文件（第二个稍后才读）");
    let a_bytes = b"before-invalidation".to_vec();
    let b_bytes = b"after-invalidation".to_vec();
    for (name, body) in [("a.txt", &a_bytes), ("b.txt", &b_bytes)] {
        if let Err(e) = remote.upload(&format!("{nas_dir}/{name}"), body.to_vec(), None).await {
            eprintln!("SELFTEST_RECONNECT_FAIL seed {name}: {e}");
            let _ = remote.remove(&[nas_dir.clone()]).await;
            return 1;
        }
    }

    println!("[3/6] 挂载 {}", mount_dir.display());
    std::fs::create_dir_all(&mount_dir).ok();
    let cfg = OnDemandConfig {
        task_id: 0,
        task_name: format!("selftest-rc-{ts}"),
        identifier: format!("selftest-rc-{ts}"),
        mountpoint: mount_dir.clone(),
        nas_root: nas_dir.clone(),
        cache_root,
        cache_limit_bytes: tasks::ondemand::DEFAULT_CACHE_LIMIT_BYTES,
    };
    let ops: Arc<dyn RemoteOps> = remote.clone();
    let db_for_mount = db.clone();
    let mount = match tokio::task::spawn_blocking(move || {
        OnDemandMount::start(
            cfg,
            ops,
            db_for_mount,
            FileFilter::from_db(None),
        )
    })
    .await
    {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => {
            eprintln!("SELFTEST_RECONNECT_FAIL mount: {e}");
            let _ = remote.remove(&[nas_dir.clone()]).await;
            return 1;
        }
        Err(e) => {
            eprintln!("SELFTEST_RECONNECT_FAIL mount task: {e}");
            return 1;
        }
    };

    let mut ok = true;
    println!("[4/6] 正常读取 a.txt（验证挂载可用）");
    match std::fs::read(mount_dir.join("a.txt")) {
        Ok(b) if b == a_bytes => println!("      a.txt 内容一致 ✓"),
        other => {
            eprintln!("SELFTEST_RECONNECT_FAIL read a: {other:?}");
            ok = false;
        }
    }

    println!("[5/6] 顶掉挂载会话（换新 token），再读 b.txt（必须自动重连）");
    // 真实故障是这样发生的：他处（另一台设备/另一进程）重新认证后拿到新 token，
    // 旧 token 立即失效，挂载持有的会话在下一次 RPC 收到 errno 4224 并自断。
    // 这里用一个无效的旧 token 触发 `restore_session` 走 tokenLogin 换新 token，
    // 从而让挂载手里的旧 token 失效。
    let mut stale = acc.clone();
    stale.token = "stale-token-for-reconnect-test".into();
    match task_manager::open_account_client(&db, &stale).await {
        Ok(_) => println!("      已顶掉旧 token（挂载会话应被作废）"),
        Err(e) => println!("      顶替连接失败（仍继续验证）: {e}"),
    }
    let recovered = std::fs::read(mount_dir.join("b.txt"));
    match recovered {
        Ok(b) if b == b_bytes => println!("      b.txt 读取成功 ✓"),
        other => {
            eprintln!("SELFTEST_RECONNECT_FAIL read b after invalidation: {other:?}");
            ok = false;
        }
    }
    let reconnects = remote.reconnect_count();
    println!("      重连次数 = {reconnects}");
    if reconnects == 0 {
        eprintln!("SELFTEST_RECONNECT_FAIL no reconnect happened");
        ok = false;
    }

    println!("[6/6] 卸载 + 清理");
    tokio::task::spawn_blocking(move || mount.stop()).await.ok();
    let _ = remote.remove(&[nas_dir.clone()]).await;
    let _ = std::fs::remove_dir_all(mount_dir.parent().unwrap());

    if ok {
        println!("SELFTEST_RECONNECT_OK 会话失效后可自动恢复");
        0
    } else {
        1
    }
}

/// 按需同步场景：建远端目录 → 挂载 → 按需下载 → 上传 → 删除传播 → 卸载。
/// `nas` 必须是已认证的连接。
async fn run_ondemand_scenario(nas: std::sync::Arc<connect::nas_client::NasClient>) -> i32 {
    use std::sync::Arc;
    use tasks::file_filter::FileFilter;
    use tasks::ondemand::{OnDemandConfig, OnDemandMount};

    let ts = chrono::Utc::now().timestamp();
    let nas_dir = format!("vol2/1000/下载/fnsync-od-{ts}");
    let mount_dir = std::path::PathBuf::from(format!("/tmp/fnsync-od-{ts}/mnt"));
    let cache_root = std::path::PathBuf::from(format!("/tmp/fnsync-od-{ts}/cache"));

    println!("[2/6] 建 NAS 目录 {nas_dir} + 种子文件");
    if let Err(e) = nas.mkdir(&nas_dir).await {
        eprintln!("SELFTEST_ONDEMAND_FAIL mkdir: {e}");
        return 1;
    }
    let seed = format!("remote-seed-{ts}").into_bytes();
    if let Err(e) = nas
        .upload(&format!("{nas_dir}/seed.txt"), seed.clone(), None)
        .await
    {
        eprintln!("SELFTEST_ONDEMAND_FAIL seed upload: {e}");
        let _ = nas.remove(vec![nas_dir.clone()]).await;
        return 1;
    }

    println!("[3/6] FUSE 挂载 {}", mount_dir.display());
    std::fs::create_dir_all(&mount_dir).ok();
    let cfg = OnDemandConfig {
        task_id: 0,
        task_name: format!("selftest-od-{ts}"),
        identifier: format!("selftest-od-{ts}"),
        mountpoint: mount_dir.clone(),
        nas_root: nas_dir.clone(),
        cache_root,
        cache_limit_bytes: tasks::ondemand::DEFAULT_CACHE_LIMIT_BYTES,
    };
    let nas_for_mount: Arc<dyn tasks::ondemand::remote::RemoteOps> = nas.clone();
    let mount = match tokio::task::spawn_blocking(move || {
        OnDemandMount::start(
            cfg,
            nas_for_mount,
            sqlx::SqlitePool::connect_lazy("sqlite::memory:")
                .expect("memory db"),
            FileFilter::from_db(None),
        )
    })
    .await
    {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL mount: {e}");
            let _ = nas.remove(vec![nas_dir.clone()]).await;
            return 1;
        }
        Err(e) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL mount task: {e}");
            let _ = nas.remove(vec![nas_dir.clone()]).await;
            return 1;
        }
    };

    let mut ok = true;
    println!("[4/6] 读挂载点（按需下载）...");
    match std::fs::read(mount_dir.join("seed.txt")) {
        Ok(bytes) if bytes == seed => println!("      内容一致 ✓"),
        Ok(bytes) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL content mismatch: {bytes:?}");
            ok = false;
        }
        Err(e) => {
            eprintln!("SELFTEST_ONDEMAND_FAIL read: {e}");
            ok = false;
        }
    }

    println!("[5/6] 写挂载点 → 等待上传 → 删除传播 ...");
    let written = b"written via on-demand mount";
    if let Err(e) = std::fs::write(mount_dir.join("from-linux.txt"), written) {
        eprintln!("SELFTEST_ONDEMAND_FAIL write: {e}");
        ok = false;
    }
    let remote_check = format!("{nas_dir}/from-linux.txt");
    for _ in 0..30 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if nas.download(&remote_check).await.ok().as_deref() == Some(written.as_slice()) {
            break;
        }
    }
    if nas.download(&remote_check).await.ok().as_deref() != Some(written.as_slice()) {
        eprintln!("SELFTEST_ONDEMAND_FAIL upload not observed");
        ok = false;
    }
    let _ = std::fs::remove_file(mount_dir.join("from-linux.txt"));
    for _ in 0..30 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if !nas.ls(&nas_dir).await.unwrap_or_default().iter().any(|e| e.name == "from-linux.txt") {
            break;
        }
    }
    if nas.ls(&nas_dir).await.unwrap_or_default().iter().any(|e| e.name == "from-linux.txt") {
        eprintln!("SELFTEST_ONDEMAND_FAIL delete not propagated");
        ok = false;
    }

    println!("[6/6] 卸载 + 清理 ...");
    tokio::task::spawn_blocking(move || mount.stop()).await.ok();
    let _ = nas.remove(vec![nas_dir.clone()]).await;
    let _ = std::fs::remove_dir_all(mount_dir.parent().unwrap());

    if ok {
        println!("SELFTEST_ONDEMAND_OK 按需同步验证通过");
        0
    } else {
        1
    }
}

// v1 适配：ipc_tests 依赖 tauri v2 的 `tauri::test` mock runtime（v1 无对应机制），
// 暂不编译。文件保留原测试逻辑，待 v1 下找到等价 IPC 直测方案后恢复。
// #[cfg(test)]
// mod ipc_tests;

#[cfg(all(test, target_os = "linux"))]
mod render_env_tests {
    use super::apply_render_env_defaults;

    /// 回归：纯 X11 会话（无 WAYLAND_DISPLAY）也必须关掉 WebKit 合成。
    ///
    /// 麒麟 V10 SP1 + Innosilicon Fantasy II-M 的 X 服务器没有 GLX fbConfig，
    /// WebKit 的 Web 进程建 GL 表面时被回 BadValue 并 abort，窗口全白。
    /// 早期实现只在 Wayland 会话里设这个变量，正是因此漏掉了这批 X11 机器。
    /// 环境变量是全局的，本模块只有这一个测试，避免并发互相干扰。
    #[test]
    fn compositing_disabled_even_on_plain_x11() {
        let saved = std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE");
        std::env::remove_var("WEBKIT_DISABLE_COMPOSITING_MODE");

        // 纯 X11：有 DISPLAY、无 WAYLAND_DISPLAY。
        let saved_wl = std::env::var_os("WAYLAND_DISPLAY");
        std::env::remove_var("WAYLAND_DISPLAY");
        let saved_disp = std::env::var_os("DISPLAY");
        std::env::set_var("DISPLAY", ":0");

        apply_render_env_defaults();
        let got = std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE");

        // 还原，避免影响同进程其他测试。
        match saved {
            Some(v) => std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", v),
            None => std::env::remove_var("WEBKIT_DISABLE_COMPOSITING_MODE"),
        }
        match saved_wl {
            Some(v) => std::env::set_var("WAYLAND_DISPLAY", v),
            None => std::env::remove_var("WAYLAND_DISPLAY"),
        }
        match saved_disp {
            Some(v) => std::env::set_var("DISPLAY", v),
            None => std::env::remove_var("DISPLAY"),
        }

        assert_eq!(
            got.as_deref(),
            Some(std::ffi::OsStr::new("1")),
            "X11 会话下也必须设置 WEBKIT_DISABLE_COMPOSITING_MODE=1"
        );
    }
}
