# 飞牛同步 Linux 客户端（非官方）v0.2.3-20261201

> **非官方项目**：与飞牛官方无任何关联。界面与图标资源取自官方安装包，仅用于兼容性研究
> 与个人使用，未经官方授权，如有侵权请联系删除。

## 这一版改了什么

- **通用版不再挑系统**：之前客户端是在较新的系统上编译的，产物依赖 `libc6 >= 2.39`，
  Ubuntu 22.04、Debian 12 这些装不上。现在改为在 Ubuntu 22.04 环境编译，
  两个架构的 glibc 基线都降到 **2.34**，22.04 及以上都能直接装。
- **两个版本各自说清楚适用系统**：通用版给 Ubuntu / Debian 等现代发行版，
  信创版给麒麟 V10 / UOS 20。以前混在一起，很多人不知道自己该下哪个。
- **下载改到 GitHub Releases**：不再用网盘，附校验和，也不用担心链接过期。
- 代码以 GPL-3.0 在 GitHub 开源，遇到问题可以直接提 Issue。

## 这是什么

官方"飞牛同步"目前只提供 Windows 和 macOS 客户端，Linux 桌面一直没有官方支持。

本帖发布的是 Linux 第三方客户端：**基于官方 fn-sync 0.2.3（Windows/macOS）
逆向其同步协议实现**，界面直接复用官方前端（含自绘标题栏和中/英/日语言包），
登录方式和操作体验与官方客户端保持一致。

所有流量直连你自己的 NAS，账号凭据只保存在本机，不经过任何第三方服务器。

## 先选版本

| 你的系统 | 用哪个 |
|---|---|
| Ubuntu 22.04+、Debian 12+ | **通用版** |
| 麒麟 V10 SP1、UOS 20 专业版 | **信创版** |

两个版本功能完全一致，跑的是同一份业务代码，区别只在运行框架：

| | 通用版 | 信创版 |
|---|---|---|
| 运行框架 | Tauri 2 | Tauri 1.6 |
| WebKit | webkit2gtk-4.1 | webkit2gtk-4.0 |
| glibc 基线 | 2.34 | 2.28 |
| 文件管理器集成 | Nautilus | Peony（麒麟）/ DDE（UOS） |

**为什么不能合成一个**：Tauri 2 只能跑在 webkit2gtk-4.1 上，而麒麟 V10 SP1、UOS 20
的软件源里只有 webkit2gtk-4.0，glibc 也停在 2.28–2.31，这些系统只能用回退到
Tauri 1.6 的信创版。不是不想合并，是运行库这一层绕不过去。

## 功能

- **三种同步模式**：双向同步、仅上传、仅下载
- **按需同步**：基于 FUSE 的占位文件，文件只在打开时才下载，不占磁盘；
  缓存按 LRU 淘汰，右键可释放本地副本
- **会话自恢复**：NAS 侧 token 失效（别处登录踢下线、过期）后自动用长期凭据重连
- **文件管理器集成**：状态角标 + 右键菜单（下载到本地 / 释放本地副本 / 始终保留）
- **托盘与状态面板**：传输进度、暂停/继续、日志查看与导出
- **其它**：开机自启、全局上传/下载限速、目录过滤规则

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

**下载哪个**：

| 文件 | 版本 | 适用 |
|---|---|---|
| `fn-sync-client_0.2.3-20261201_amd64.deb` | 通用版 | Ubuntu / Debian amd64 |
| `fn-sync-client_0.2.3-20261201_arm64.deb` | 通用版 | Ubuntu / Debian arm64 |
| `fn-sync-client-0.2.3-20261201-x86_64.AppImage` | 通用版 | x86_64 便携版 |
| `fn-sync-client-0.2.3-20261201-aarch64.AppImage` | 通用版 | aarch64 便携版 |
| `xinchuang_fn-sync-client_0.2.3-20261201_amd64.deb` | 信创版 | UOS 20（x86_64） |
| `xinchuang_fn-sync-client_0.2.3-20261201_arm64.deb` | 信创版 | 麒麟 V10 SP1（aarch64） |
| `xinchuang_fn-sync-client-0.2.3-20261201-x86_64.AppImage` | 信创版 | x86_64 便携版 |
| `xinchuang_fn-sync-client-0.2.3-20261201-aarch64.AppImage` | 信创版 | aarch64 便携版 |

另附 `SHA256SUMS.txt`，下载后在同目录执行 `sha256sum -c SHA256SUMS.txt` 校验完整性。
走代理下载的文件同样适用这个校验值。

版本号沿用官方客户端版本（`0.2.3`），后面接构建日期，日期递增，新包可以直接覆盖升级。

## 安装

**deb 包**（推荐，含文件管理器插件）：

```bash
sudo dpkg -i <对应架构的 deb>
sudo apt -f install
```

**便携版**（AppImage，免安装）：

```bash
chmod +x <便携版文件>
./<便携版文件>
```

信创版 deb 内置 Peony（arm64）或 DDE（amd64）文件管理器插件，装完需要重启一次
文件管理器（或重新登录桌面）才会出现右键菜单和角标。便携版不含插件，
但同步、托盘、按需同步功能正常。

> **装通用版前先 `sudo apt update`**：Ubuntu 22.04 初始源里的 webkit2gtk-4.1 是 2.36，
> 低于 Tauri 2 要求的 2.41.90，更新到 jammy-updates（当前 2.50.4）才满足依赖。
> Debian 12 及更新的发行版默认就是新版本。

## 已验证环境

信创版（真机安装验证）：

| 系统 | CPU | 架构 | 验证内容 |
|---|---|---|---|
| 麒麟 V10 SP1 | 飞腾 D2000 | aarch64 | deb 安装、Peony 集成、按需同步 |
| 麒麟 V10 SP1 | 麒麟 990 | aarch64 | deb 安装、wayland 会话、按需同步 |
| UOS 20 专业版 | — | x86_64 | deb 安装、DDE 集成、按需同步 |

通用版：Ubuntu 26.04（x86_64）完成 deb 与便携版的构建和运行验证；
aarch64 产物在 Ubuntu 22.04 环境下构建（glibc 符号上限 2.34），真机验证待补。

## 已知限制

- 按需同步依赖系统 fuse 与 `fusermount3`；麒麟 134 等只有 `fusermount` 的系统会自动回退
- 协议为逆向所得，官方客户端更新后可能失效，需要重新抓包校准
- 通用版 aarch64 与龙芯等架构尚缺真机验证
- 本次只提供 deb 与便携版，rpm 包暂未提供
- 非官方项目，不保证与官方客户端行为完全一致

## 反馈

问题请提到 GitHub Issues：
**https://github.com/xmlijian/fn-sync-linux-unofficial/issues**

请附上系统版本、架构、安装包类型和相关日志（**注意隐去 NAS 地址与账号信息**）。
