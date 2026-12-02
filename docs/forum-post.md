# 飞牛同步 Linux 客户端 v0.2.3 —— Windows/macOS 官方客户端的 Linux 移植

> **非官方项目**：与飞牛官方无任何关联。界面与图标资源取自官方安装包，仅用于兼容性研究
> 与个人使用，未经官方授权，如有侵权请联系删除。

## 这一版更新了什么

如果之前用过本帖的旧版本，这次值得重下一次：

- **按需同步上线**：用 FUSE 复刻了官方的"文件按需同步"——文件只在打开时才下载，
  不占本地磁盘，右键可释放本地副本。官方客户端在 Linux 上是不支持这个的。
- **国产化系统正式支持**：麒麟 V10 SP1、UOS 20 现在有专门的**信创版**，
  带 Peony / DDE 文件管理器的右键菜单和状态角标，已在真机验证。
- **装不上的问题修好了**：上一版是在较新的系统上编译的，依赖 `libc6 >= 2.39`，
  Ubuntu 22.04、Debian 12 装不上。现在 glibc 基线降到 **2.34**，22.04 及以上都能装。
- **下载改到 GitHub Releases**：不再用网盘，附校验和，不用怕链接过期；
  代码以 GPL-3.0 开源，问题可以直接提 Issue。

## 这是什么

官方"飞牛同步"目前只提供 Windows 和 macOS 客户端，Linux 桌面用户一直没有官方支持。

本帖发布的是我为 Linux 平台开发的第三方客户端：**基于官方 Windows/macOS 0.2.3 版本
逆向其同步协议实现**，界面直接复用官方前端（含自绘标题栏和中/英/日语言包），
登录方式和操作体验与官方客户端保持一致。

所有流量都直连你自己的 NAS，账号凭据只保存在本机，不经过任何第三方服务器。

## 选哪个版本

两个版本功能完全一致，跑的是同一份业务代码，区别只在运行框架和平台集成：

| 你的系统 | 用哪个 |
|---|---|
| Ubuntu 22.04+、Debian 12+ 等 | **通用版** |
| 麒麟 V10 SP1、UOS 20 专业版 | **信创版** |

| | 通用版 | 信创版 |
|---|---|---|
| 运行框架 | Tauri 2 | Tauri 1.6 |
| WebKit 运行库 | webkit2gtk-4.1 | webkit2gtk-4.0 |
| glibc 基线 | 2.34 | 2.28 |
| 文件管理器集成 | Nautilus | Peony（麒麟）/ DDE（UOS） |

**为什么不能合成一个包**：Tauri 2 只能跑在 webkit2gtk-4.1 上，而麒麟 V10 SP1、UOS 20
的软件源里只有 webkit2gtk-4.0，glibc 也停在 2.28–2.31，这些系统只能用回退到
Tauri 1.6 的信创版。不是不想合并，是运行库这一层绕不过去。

## 功能特性

- 三种同步模式：双向同步 / 仅上传 / 仅下载
- 文件变动实时同步（本地监听，秒级触发）
- 目录过滤规则 + 选择性同步
- 冲突保护：双向模式传播删除并保留修改冲突副本；单向模式删除源端时保留目标端副本
- **按需同步**：文件仅占位不占磁盘，打开时才下载；缓存按 LRU 淘汰（默认上限 10 GiB），
  右键可释放本地副本；缓存目录的孤儿副本会自动回收
- 文件管理器状态角标 + 右键菜单（下载到本地 / 释放本地副本 / 始终保留）
- 任务暂停 / 继续，断网自动恢复
- 全局上传 / 下载限速
- 系统托盘常驻：关闭窗口最小化到托盘，托盘菜单"打开飞牛同步 / 退出"
- 开机自启动（可开关）
- 同步日志：按数量 / 天数自动清理，可导出 gzip 归档
- 访问令牌过期自动续期，无需反复登录
- 支持 FN Connect（fnid）中继地址，也可用 IP / 域名直连

## 下载

**原地址（GitHub Releases）**

**https://github.com/xmlijian/fn-sync-linux-unofficial/releases/tag/v0.2.3**

**国内代理加速**

GitHub 直连慢或者打不开时，在完整下载链接前面加上下面任一前缀即可，文件完全相同：

- `https://ghproxy.net/`
- `https://gh-proxy.com/`
- `https://ghfast.top/`

例如要下载 `fn-sync-client_0.2.3-20261201_amd64.deb`，原链接是：

```
https://github.com/xmlijian/fn-sync-linux-unofficial/releases/download/v0.2.3/fn-sync-client_0.2.3-20261201_amd64.deb
```

改成走代理：

```
https://ghproxy.net/https://github.com/xmlijian/fn-sync-linux-unofficial/releases/download/v0.2.3/fn-sync-client_0.2.3-20261201_amd64.deb
```

也可以命令行直接下：

```bash
# 原地址
wget https://github.com/xmlijian/fn-sync-linux-unofficial/releases/download/v0.2.3/fn-sync-client_0.2.3-20261201_amd64.deb

# 代理
wget https://ghproxy.net/https://github.com/xmlijian/fn-sync-linux-unofficial/releases/download/v0.2.3/fn-sync-client_0.2.3-20261201_amd64.deb
```

> 代理服务由第三方提供，可能随时失效或限速。原地址始终有效，代理只是备选。

**下载哪个文件**：

| 文件 | 版本 | 适用 |
|---|---|---|
| `fn-sync-client_0.2.3-20261201_amd64.deb` | 通用版 | Ubuntu / Debian x86_64 |
| `fn-sync-client_0.2.3-20261201_arm64.deb` | 通用版 | Ubuntu / Debian arm64 |
| `fn-sync-client-0.2.3-20261201-x86_64.AppImage` | 通用版 | x86_64 便携版 |
| `fn-sync-client-0.2.3-20261201-aarch64.AppImage` | 通用版 | aarch64 便携版 |
| `xinchuang_fn-sync-client_0.2.3-20261201_amd64.deb` | 信创版 | UOS 20（x86_64） |
| `xinchuang_fn-sync-client_0.2.3-20261201_arm64.deb` | 信创版 | 麒麟 V10 SP1（aarch64） |
| `xinchuang_fn-sync-client-0.2.3-20261201-x86_64.AppImage` | 信创版 | x86_64 便携版 |
| `xinchuang_fn-sync-client-0.2.3-20261201-aarch64.AppImage` | 信创版 | aarch64 便携版 |

另附 `SHA256SUMS.txt`，下载后在同目录执行 `sha256sum -c SHA256SUMS.txt` 校验完整性，
走代理下载的文件同样适用。版本号沿用官方客户端版本（`0.2.3`）加构建日期，
日期递增，新包可以直接覆盖升级。

## 安装

**deb（Ubuntu / Debian / 麒麟 / UOS）**

```bash
sudo dpkg -i <对应架构的 deb>
# 提示缺依赖时执行：
sudo apt -f install
```

也可以双击 deb 包用软件中心安装。

> **通用版的文件管理器角标和右键菜单需要 `python3-nautilus`**（Ubuntu 默认不装）。
> 装了才有图标角标和右键菜单，没装不影响同步本身：
>
> ```bash
> sudo apt install python3-nautilus
> ```

信创版 deb 内置 Peony（arm64）或 DDE（amd64）
文件管理器插件，装完需要重启一次文件管理器（或重新登录桌面）才会出现右键菜单和角标。

**便携版（AppImage，免安装）**

```bash
chmod +x <便携版文件>
./<便携版文件>
```

便携版不向系统目录写文件，因此**不含文件管理器插件**（没有右键菜单和角标），
但同步、托盘、按需同步功能与 deb 版一致。

> **装通用版前先 `sudo apt update`**：Ubuntu 22.04 初始源里的 webkit2gtk-4.1 是 2.36，
> 低于 Tauri 2 要求的 2.41.90，更新到 jammy-updates（当前 2.50.4）才满足依赖。
> Debian 12 及更新的发行版默认就是新版本。

## 使用方法

1. **NAS 端**：fnOS 应用中心安装 / 启用"同步"应用（与官方 Windows/macOS 客户端要求一致）
2. **客户端**：启动后输入 NAS 地址，通过网页授权登录（与官方一致）
3. 创建同步任务：选择本地目录和 NAS 目录、同步模式、过滤规则
4. 关闭窗口会最小化到托盘，后台持续同步；真正退出请用托盘菜单"退出"

按需同步的用法：创建任务时勾选"按需同步"，电脑端目录必须是**空文件夹**（与官方
macOS 的 CloudStorage 目录语义一致），挂载后目录内容由 NAS 实时提供。文件在文件管理器里
显示为占位，双击打开时才真正下载；右键可"释放本地副本"腾出空间。

## 系统要求

- **NAS**：fnOS，同步服务端已启用
- **通用版**：x86_64 或 arm64 Linux，需要 `libwebkit2gtk-4.1` 运行库
  （Ubuntu 22.04+ / Debian 12+ 等较新发行版自带，deb 已声明依赖）
- **信创版**：麒麟 V10 SP1、UOS 20，需要 `libwebkit2gtk-4.0`（这两个系统桌面预装，
  离线 `dpkg -i` 即可，无需联网补依赖）
- **按需同步**：需要内核 fuse 模块和 `fuse3` 包（deb 已声明依赖）；麒麟 134 等只有
  fuse2 的系统会自动回退到 `fusermount`

## 测试情况

**本帖 v0.2.3（构建日期 20261201）已实测：**

通用版（Ubuntu 26.04 x86_64，Wayland 会话）：安装 → 登录 → 同步全流程；
deb 与便携版均完成构建和运行验证。

信创版（真机安装验证）：

| 系统 | CPU | 架构 | 验证内容 |
|---|---|---|---|
| 麒麟 V10 SP1 | 飞腾 D2000 | aarch64 | deb 安装、Peony 集成、按需同步 |
| 麒麟 V10 SP1 | 麒麟 990 | aarch64 | deb 安装、wayland 会话、按需同步 |
| UOS 20 专业版 | — | x86_64 | deb 安装、DDE 集成、按需同步 |

真实 fnOS NAS 回归测试通过：上传/下载内容一致性、Unicode 文件名、改名/删除、
双向/仅上传/仅下载三种模式、目录与扩展名/大小过滤、冲突保留副本、限速、暂停/继续、
真实断线自动重连、令牌过期自动续期。单元测试与界面渲染检查（基于真实 IPC 数据样例）
全部通过。

**未覆盖（欢迎反馈）：**

- 通用版 aarch64 包为构建产物，未在 ARM 真机验证
- 龙芯等其它架构尚未构建
- 开机自启动的系统级重启场景未实测
- 局域网 mDNS 自动发现在实际用户网络环境未验证

## 已知限制

- **检查更新未接入**：客户端内"检查更新"会提示暂不支持，更新请关注本帖或 Releases
- **开机自启动会弹出主窗口**：暂不支持静默启动到托盘
- 按需同步依赖系统 fuse 与 `fusermount3`；麒麟 134 等只有 `fusermount` 的系统自动回退
- 本次只提供 deb 与便携版（AppImage），**rpm 包暂未提供**
- 协议为逆向所得，官方客户端更新后可能失效，需要重新抓包校准
- 非官方项目，不保证与官方客户端行为完全一致

## 声明

- 本项目为个人开发的第三方客户端，与飞牛官方无关；同步协议通过官方 Windows/macOS
  客户端分析获得
- 代码以 GPL-3.0 开源；`official-ui`、图标等取自官方安装包的资源不在该许可范围内
- 使用前请先在测试目录验证；重要数据请自行保持备份，使用风险自负
- 如官方认为本帖不合适，联系我即下架

## 反馈

问题请提到 GitHub Issues：
**https://github.com/xmlijian/fn-sync-linux-unofficial/issues**

也可以在帖内回帖，请附上：

1. 发行版及版本号、桌面环境（X11 / Wayland）
2. 使用的版本（通用版 / 信创版）、架构、安装包类型（deb / 便携版）
3. 问题现象与复现步骤
4. 日志文件：设置 → 导出日志文件（gzip 归档，内含同步日志和运行日志）

**注意隐去 NAS 地址与账号信息。**
