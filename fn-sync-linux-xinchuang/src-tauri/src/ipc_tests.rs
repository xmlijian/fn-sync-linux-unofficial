//! Exercise actual Tauri argument deserialization and command responses used by the UI.
use crate::{commands, AppState};
use serde_json::{json, Value};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};

fn invoke(window: &tauri::WebviewWindow<MockRuntime>, cmd: &str, args: Value) -> Value {
    tauri::test::get_ipc_response(
        window,
        tauri::webview::InvokeRequest {
            cmd: cmd.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.into(),
        },
    )
    .unwrap_or_else(|e| panic!("{cmd} rejected: {e:?}"))
    .deserialize()
    .unwrap()
}

#[test]
fn ui_task_creation_settings_logs_and_deletion_contracts() {
    crate::tasks::ondemand::ownership::isolate_test_data_dir();
    let temp = tempfile::tempdir().unwrap();
    let db = tauri::async_runtime::block_on(async {
        let db = crate::service::database::open_db(&temp.path().join("db.sqlite"))
            .await
            .unwrap();
        crate::service::database::migrate(&db).await.unwrap();
        db
    });
    let state = AppState {
        db,
        task_manager: tokio::sync::Mutex::new(crate::task_manager::TaskManager::new()),
        last_auth_result: parking_lot::Mutex::new(None),
        oauth_proxy: parking_lot::Mutex::new(None),
        traffic: crate::traffic::TrafficCounter::new(),
    };
    let app = mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::add_task,
            commands::get_task_by_id,
            commands::get_all_tasks,
            commands::delete_task,
            commands::pause_task,
            commands::get_filter_rule_by_task_id,
            commands::update_task,
            commands::edit_open_cloud,
            commands::query_logs,
            commands::add_log,
            commands::get_global_tasks_status,
            commands::get_task_status_summary,
            commands::is_path_sync_root_command,
            commands::is_external_device_path,
            commands::save_folder_filter_paths,
            commands::get_folder_filter_paths,
            commands::cmd_get_folder_list_with_params,
            commands::export_log_file,
            commands::validate_app_name,
            commands::update_system_table,
            commands::get_all_system_table
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let local = temp.path().join("local");
    std::fs::create_dir_all(local.join("中文目录")).unwrap();
    // 按需同步（open_cloud）要求电脑目录为空；普通同步的 local 目录故意是有内容的。
    let mount = temp.path().join("mount");
    std::fs::create_dir_all(&mount).unwrap();
    assert_eq!(
        invoke(&window, "is_path_sync_root_command", json!({"path":local})),
        false
    );
    assert_eq!(
        invoke(&window, "is_external_device_path", json!({"path":local})),
        false
    );
    let id=invoke(&window,"add_task",json!({"task":{
        "name":"UI task","address":"test","conn_type":"ip","uuid":"1","identifier":"qa",
        "mode":"bisynchronous","nas_path":"vol1/1000/test","pc_path":mount,"nas_acc_id":0,"open_cloud":true,
        "filter_rule":{"ignore_dotfiles":1,"enable_ignore_ext":1,"ignore_extensions":"lnk,pst,swp",
            "enable_size_lower":0,"size_lower_bound":"0","enable_size_upper":0,"size_upper_bound":"0"}
    }})).as_i64().unwrap();
    let rule = invoke(&window, "get_filter_rule_by_task_id", json!({"taskId":id}));
    assert_eq!(rule["ignore_extensions"], "lnk,pst,swp");
    invoke(
        &window,
        "edit_open_cloud",
        json!({"taskId":id,"openCloud":false}),
    );
    invoke(
        &window,
        "update_task",
        json!({"id":id,"updateData":{"mode":"downloadonly","filter_rule":{"ignore_extensions":"bak","size_lower_bound":"10"}}}),
    );
    assert_eq!(
        invoke(&window, "get_task_by_id", json!({"id":id}))["mode"],
        "downloadonly"
    );
    assert_eq!(
        invoke(&window, "get_filter_rule_by_task_id", json!({"taskId":id}))["ignore_extensions"],
        "bak"
    );
    invoke(
        &window,
        "add_log",
        json!({"log":{"task_id":id,"name":"uploaded.txt","path":"uploaded.txt","sync_folder":"UI task","action_code":1,"status":1}}),
    );
    let logs = invoke(
        &window,
        "query_logs",
        json!({"params":{"taskId":id,"pageSize":25,"page":1,"actionCode":null,"startTime":"","endTime":""}}),
    );
    assert!(logs["list"].is_array());
    assert_eq!(logs["total"], 1);
    assert_eq!(logs["list"].as_array().unwrap().len(), 1);
    let page_two = invoke(
        &window,
        "query_logs",
        json!({"params":{"taskId":id,"pageSize":1,"page":2}}),
    );
    assert!(page_two["list"].as_array().unwrap().is_empty());
    let filtered = invoke(
        &window,
        "query_logs",
        json!({"params":{"taskId":id+1,"pageSize":25,"page":1}}),
    );
    assert_eq!(filtered["total"], 0);
    invoke(
        &window,
        "update_system_table",
        json!({"key":"global_upload_speed_limit","value":"64"}),
    );
    let started = std::time::Instant::now();
    tauri::async_runtime::block_on(crate::traffic::throttle(4096, true));
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(50),
        "saved speed setting did not apply immediately"
    );
    invoke(
        &window,
        "update_system_table",
        json!({"key":"global_upload_speed_limit","value":"-1"}),
    );
    let settings = invoke(&window, "get_all_system_table", json!({}));
    assert!(settings
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["key"] == "global_upload_speed_limit" && row["value"] == "-1"));
    invoke(
        &window,
        "update_system_table",
        json!({"key":"log_save_size","value":"0"}),
    );
    assert_eq!(
        invoke(
            &window,
            "query_logs",
            json!({"params":{"startTime":"","endTime":"","page":1}})
        )["total"],
        1
    );
    invoke(
        &window,
        "add_log",
        json!({"log":{"task_id":id,"name":"most-recent.txt","path":"most-recent.txt","action_code":1,"status":1}}),
    );
    invoke(
        &window,
        "update_system_table",
        json!({"key":"log_save_size","value":"1"}),
    );
    let retained = invoke(
        &window,
        "query_logs",
        json!({"params":{"startTime":"","endTime":"","page":1}}),
    );
    assert_eq!(retained["total"], 1);
    assert_eq!(retained["list"][0]["name"], "most-recent.txt");
    let exported = invoke(
        &window,
        "export_log_file",
        json!({"path":temp.path().join("同步日志")}),
    )
    .as_str()
    .unwrap()
    .to_string();
    assert!(std::fs::read(&exported).unwrap().starts_with(&[0x1f, 0x8b]));
    assert!(std::process::Command::new("tar")
        .arg("-tzf")
        .arg(&exported)
        .output()
        .unwrap()
        .status
        .success());
    assert!(exported.ends_with("同步日志.tar.gz"));
    let records = std::process::Command::new("tar")
        .arg("-xOzf")
        .arg(&exported)
        .arg("sync-logs.jsonl")
        .output()
        .unwrap();
    assert!(records.status.success());
    let record: Value = serde_json::from_slice(&records.stdout).unwrap();
    assert_eq!(record["name"], "most-recent.txt");
    std::fs::remove_file(exported).unwrap();
    let counts = invoke(&window, "get_global_tasks_status", json!({}));
    assert_eq!(counts["task_count"], 1);
    for key in [
        "paused_count",
        "connecting_count",
        "account_exception_count",
        "permission_exception_count",
        "task_exception_count",
        "sync_failed_count",
        "processing_count",
        "execute_count",
        "completed_count",
        "sync_error_count",
    ] {
        assert!(counts[key].is_number(), "missing {key}");
    }
    invoke(&window, "pause_task", json!({"taskId":id}));
    assert_eq!(
        invoke(&window, "get_task_by_id", json!({"id":id}))["status"],
        3
    );
    let summary = invoke(&window, "get_task_status_summary", json!({"taskId":id}));
    assert!(summary["processing_count"].is_number());
    invoke(
        &window,
        "save_folder_filter_paths",
        json!({"taskId":id,"folderPaths":["中文目录"]}),
    );
    assert_eq!(
        invoke(&window, "get_folder_filter_paths", json!({"taskId":id})),
        json!(["中文目录"])
    );
    let dirs = invoke(
        &window,
        "cmd_get_folder_list_with_params",
        json!({"nasAccId":0,"pcPath":local,"nasPath":"vol1/1000/test","mode":"uploadonly"}),
    );
    assert!(dirs.is_array());
    if let Ok(destination) = std::env::var("FN_SYNC_UI_FIXTURES") {
        let fixtures = json!({
            "get_all_tasks":invoke(&window,"get_all_tasks",json!({})),
            "get_filter_rule_by_task_id":invoke(&window,"get_filter_rule_by_task_id",json!({"taskId":id})),
            "query_logs":logs,"get_global_tasks_status":counts,"get_task_status_summary":summary,
            "get_all_system_table":[{"key":"language","value":"zh"}],
            "get_all_nas_accounts":[{"id":0,"nas_name":"QA NAS","address":"qa.invalid:5667","username":"qa","uid":1000,"conn_type":"ip","failed_code":0}],
            "get_extended_logs":[],"get_logs_by_size":[],"get_folder_filter_paths":["中文目录"],
            "cmd_get_folder_list_with_params":dirs,"cmd_get_folder_list":dirs,"cmd_get_folder_layer":[],
            "get_device_id":"qa-device","get_git_hash":"qa","get_traffic_query":{"tx":0,"rx":0},
            "get_autostart_state":false,"is_webview_debug":true
        });
        std::fs::write(destination, serde_json::to_vec(&fixtures).unwrap()).unwrap();
    }
    invoke(&window, "delete_task", json!({"id":id}));
    assert_eq!(invoke(&window, "get_all_tasks", json!({})), json!([]));
}

#[test]
#[ignore = "read-only check against FN_SYNC_TEST_DB with existing sync logs"]
fn saved_sync_logs_are_visible_with_actual_ui_date_payload() {
    let path = std::env::var("FN_SYNC_TEST_DB").expect("existing sync database path");
    assert!(std::path::Path::new(&path).is_file());
    let db = tauri::async_runtime::block_on(crate::service::database::open_db(
        std::path::Path::new(&path),
    ))
    .unwrap();
    let state = AppState {
        db,
        task_manager: tokio::sync::Mutex::new(crate::task_manager::TaskManager::new()),
        last_auth_result: parking_lot::Mutex::new(None),
        oauth_proxy: parking_lot::Mutex::new(None),
        traffic: crate::traffic::TrafficCounter::new(),
    };
    let app = mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::query_logs,
            commands::export_log_file
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let result = invoke(
        &window,
        "query_logs",
        json!({"params":{"isDir":null,"keyword":"","taskId":null,"status":null,"actionCode":null,"pageSize":25,"startTime":"","endTime":"","page":1}}),
    );
    let total = result["total"].as_i64().unwrap();
    assert!(total > 0, "expected saved sync records");
    assert_eq!(
        result["list"].as_array().unwrap().len(),
        total.min(25) as usize
    );
    let start = (crate::service::database::now_ms() - 7 * 86_400_000).to_string();
    let dated = invoke(
        &window,
        "query_logs",
        json!({"params":{"startTime":start,"endTime":"","pageSize":25,"page":1}}),
    );
    assert!(
        dated["total"].as_i64().unwrap() > 0,
        "recent sync logs missing with string timestamp filter"
    );
    let temp = tempfile::tempdir().unwrap();
    let archive = invoke(
        &window,
        "export_log_file",
        json!({"path":temp.path().join("existing-sync-logs.tar.gz")}),
    );
    let archive = archive.as_str().unwrap();
    let exported = std::process::Command::new("tar")
        .arg("-xOzf")
        .arg(archive)
        .arg("sync-logs.jsonl")
        .output()
        .unwrap();
    assert!(exported.status.success());
    let count = String::from_utf8(exported.stdout).unwrap().lines().count();
    assert!(count > 0, "export contained no saved sync records");
    eprintln!("Verified real sync log export: {count} records");
    eprintln!(
        "Verified saved sync logs: {total}; first page: {}",
        result["list"].as_array().unwrap().len()
    );
}

/// 真实端到端：走界面用的同一条 IPC 命令路径，在真实 NAS 上跑
/// 「创建按需任务 → 删除 → 目录里留下文件 → 重建 → 再删除」。
///
/// 这条用例锁死本次两个回归：
///  1. add_task 必须自己启动按需挂载（不能依赖界面后续调用 save_folder_filter_paths，
///     否则用户跳过“规则设置”步骤时任务永远停在 status=0，界面显示同步中却不挂载）；
///  2. 删除任务后重建必须能接管遗留文件，而不是提示“请新建空文件夹”。
///
/// 需要真实 NAS，默认忽略：
///   FN_SYNC_E2E_DB=/tmp/e2e.sqlite FN_SYNC_E2E_NAS_PATH=vol1/1000/x \
///     cargo test --lib -- --ignored --test-threads=1 ondemand_task_lifecycle
#[test]
#[ignore = "needs a real NAS"]
fn ondemand_task_lifecycle_through_ipc() {
    use crate::tasks::ondemand::{is_fuse_mount, ownership};

    let db_path = match std::env::var("FN_SYNC_E2E_DB") {
        Ok(p) => p,
        Err(_) => {
            eprintln!("skip: FN_SYNC_E2E_DB not set");
            return;
        }
    };
    let nas_path = std::env::var("FN_SYNC_E2E_NAS_PATH")
        .unwrap_or_else(|_| "vol1/1000/威特文档".to_string());
    ownership::isolate_test_data_dir();

    let db = tauri::async_runtime::block_on(async {
        let db = crate::service::database::open_db(std::path::Path::new(&db_path))
            .await
            .unwrap();
        crate::service::database::migrate(&db).await.unwrap();
        db
    });
    let (acc_id, address, conn_type, username): (i64, String, String, String) =
        tauri::async_runtime::block_on(
            sqlx::query_as(
                "SELECT id,address,conn_type,username FROM nas_accounts \
                 WHERE address LIKE '%:%' ORDER BY id LIMIT 1",
            )
            .fetch_one(&db),
        )
        .expect("no NAS account in FN_SYNC_E2E_DB");
    // 与界面一致：identifier 由用户名和地址拼出。
    let identifier = format!("tieren.SyncFile-{username}-{address}");
    let uuid = format!("e2e-{}", std::process::id());
    let state = AppState {
        db,
        task_manager: tokio::sync::Mutex::new(crate::task_manager::TaskManager::new()),
        last_auth_result: parking_lot::Mutex::new(None),
        oauth_proxy: parking_lot::Mutex::new(None),
        traffic: crate::traffic::TrafficCounter::new(),
    };
    let app = mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::add_task,
            commands::delete_task,
            commands::get_task_by_id,
            commands::get_task_status_summary,
            commands::save_folder_filter_paths
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();

    let parent = tempfile::tempdir().unwrap();
    let mount_dir = parent.path().join("按需目录");
    std::fs::create_dir_all(&mount_dir).unwrap();
    let create = |name: &str| {
        json!({"task":{
            "name":name,"address":address,"conn_type":conn_type,"uuid":uuid,
            "identifier":identifier,"mode":"bisynchronous","nas_path":nas_path,
            "pc_path":mount_dir,"nas_acc_id":acc_id,"open_cloud":true
        }})
    };

    // ① 创建：命令返回时挂载必须已经就绪（这正是之前缺失的行为）
    let id = invoke(&window, "add_task", create("e2e-按需")).as_i64().unwrap();
    assert!(
        is_fuse_mount(&mount_dir),
        "add_task 返回后应立即挂载，而不是等界面再调 save_folder_filter_paths"
    );
    let status = invoke(&window, "get_task_status_summary", json!({"taskId":id}));
    assert_eq!(status["running"], true, "任务未运行: {status}");
    eprintln!("① 创建即挂载 OK id={id} status={status}");

    // ①b 界面在“规则设置”里填了排除目录时，会紧接着提交过滤路径并触发 reload
    // （stop → start）。按需挂载必须能扛住这次重载，不能停掉后再也起不来。
    invoke(
        &window,
        "save_folder_filter_paths",
        json!({"taskId":id,"folderPaths":["临时","缓存"]}),
    );
    assert!(is_fuse_mount(&mount_dir), "提交过滤路径触发 reload 后应仍在挂载");
    let status = invoke(&window, "get_task_status_summary", json!({"taskId":id}));
    assert_eq!(status["running"], true, "reload 后任务未运行: {status}");
    eprintln!("①b 提交过滤路径 reload 后仍挂载 OK status={status}");

    // ② 删除：卸载，但归属标记保留（否则重建后被当成陌生目录）
    invoke(&window, "delete_task", json!({"id":id}));
    assert!(!is_fuse_mount(&mount_dir), "删除任务后应卸载");
    assert!(
        ownership::lookup(&mount_dir).is_some(),
        "删除任务必须保留归属标记"
    );
    eprintln!("② 删除后已卸载、标记保留 OK");

    // ③ 目录里出现遗留文件后重建：必须接管并移到备份，不能要求用户手清
    std::fs::write(mount_dir.join("legacy.txt"), b"keep me").unwrap();
    std::fs::create_dir_all(mount_dir.join("子目录")).unwrap();
    std::fs::write(mount_dir.join("子目录").join("deep.txt"), b"deep").unwrap();
    let id2 = invoke(&window, "add_task", create("e2e-按需")).as_i64().unwrap();
    assert!(is_fuse_mount(&mount_dir), "重建后应重新挂载");
    let backup = std::fs::read_dir(parent.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().contains(".fnsync-leftover-"))
                .unwrap_or(false)
        })
        .expect("遗留文件应被移到 *fnsync-leftover-* 目录");
    assert_eq!(std::fs::read(backup.join("legacy.txt")).unwrap(), b"keep me");
    assert_eq!(
        std::fs::read(backup.join("子目录").join("deep.txt")).unwrap(),
        b"deep"
    );
    eprintln!("③ 重建接管遗留文件 OK id={id2} backup={}", backup.display());

    // ④ 收尾：停掉挂载，避免留下测试实例
    invoke(&window, "delete_task", json!({"id":id2}));
    assert!(!is_fuse_mount(&mount_dir));
    eprintln!("④ 收尾卸载 OK");
}
