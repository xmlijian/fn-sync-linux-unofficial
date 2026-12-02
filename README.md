# 飞牛同步 Linux 客户端（非官方）

> **非官方声明**：本项目为非官方的 Linux 客户端，`official-ui/` 前端产物与图标等资源
> 来源于飞牛官方安装包，仅用于个人使用与兼容性研究，与飞牛官方无直接关联，
> 未经官方授权。如有侵权，请联系删除。

非官方的飞牛（fnOS）同步客户端 Linux 移植，逆向自官方 fn-sync 0.2.3（Windows/macOS）。
同一份业务代码（NAS 连接、同步引擎、按需同步 FUSE、日志与设置界面）跑在两个框架变体上，
面向较新的发行版与国产化信创系统分别提供安装包。

[下载](#下载) · [安装](#安装) · [已验证环境](#已验证环境) · [从源码构建](#从源码构建) · [许可证](#许可证)

## 特性

- **三种同步模式**：双向同步、仅上传、仅下载；
- **按需同步**：基于 FUSE 的占位文件与本地缓存，文件管理器角标显示状态；
- **会话自恢复**：NAS 侧 token 失效后自动用长期凭据重连；
- **文件管理器集成**：Nautilus（通用版）、Peony / DDE（信创版）的角标与右键菜单；
- **托盘与状态面板**：传输进度、暂停/继续、日志查看；
- **多架构**：amd64 与 aarch64；信创版覆盖麒麟 V10 SP1、UOS 20 专业版。

## 选择哪个版本

两个版本功能完全一致（共用同一份业务代码），差别只在运行框架和平台集成：

| 你的系统 | 用哪个版本 |
|---|---|
| Ubuntu 22.04+、Debian 12+ 等现代发行版 | **通用版** |
| 麒麟 V10 SP1、UOS 20 专业版（x86_64 / aarch64） | **信创版** |

| | 通用版 | 信创版 |
|---|---|---|
| 目录 | `fn-sync-linux-generic/` | `fn-sync-linux-xinchuang/` |
| 运行框架 | Tauri 2.x | Tauri 1.6 |
| WebKit / libsoup | webkit2gtk-**4.1** / soup3 | webkit2gtk-**4.0** / soup2 |
| glibc 基线 | 2.34 | 2.28 |
| 文件管理器集成 | Nautilus | Peony（麒麟）/ DDE（UOS） |
| 构建环境 | ubuntu:22.04 容器 | debian:buster 容器 |

**为什么分两个版本**：Tauri 能用的版本取决于系统的 WebKit 运行库。Tauri 2 只能跑在
webkit2gtk-4.1（libsoup3）之上；麒麟 V10 SP1、UOS 20 的软件源里只有 webkit2gtk-4.0
（libsoup2），且 glibc 停在 2.28–2.31，因此这些系统必须用退回 Tauri 1.6 的信创版。

两个版本的框架胶水差异（托盘、插件、权限模型）见各目录下的 `README.md`。

## 下载

预构建安装包见 [Releases](https://github.com/xmlijian/fn-sync-linux-unofficial/releases)，
附 `SHA256SUMS.txt` 校验文件。

| 版本 | 系统 | 文件 |
|---|---|---|
| 通用版 | Ubuntu / Debian amd64 | `fn-sync-client_0.2.3-20261201_amd64.deb` |
| 通用版 | Ubuntu / Debian arm64 | `fn-sync-client_0.2.3-20261201_arm64.deb` |
| 通用版 | x86_64 便携版 | `fn-sync-client-0.2.3-20261201-x86_64.AppImage` |
| 通用版 | aarch64 便携版 | `fn-sync-client-0.2.3-20261201-aarch64.AppImage` |
| 信创版 | 麒麟 V10 / UOS（x86_64） | `xinchuang_fn-sync-client_0.2.3-20261201_amd64.deb` |
| 信创版 | 麒麟 V10 / UOS（aarch64） | `xinchuang_fn-sync-client_0.2.3-20261201_arm64.deb` |
| 信创版 | x86_64 便携版 | `xinchuang_fn-sync-client-0.2.3-20261201-x86_64.AppImage` |
| 信创版 | aarch64 便携版 | `xinchuang_fn-sync-client-0.2.3-20261201-aarch64.AppImage` |

版本号沿用上游官方客户端（当前 `0.2.3`），后面接构建日期（如 `0.2.3-20261201`），
日期递增，因此新版可直接覆盖升级旧包。

## 安装

**deb 包**（推荐，含文件管理器插件）：

```bash
# Debian / Ubuntu / 麒麟 / UOS
sudo dpkg -i <deb 文件>
sudo apt -f install
```

**便携版**（AppImage，免安装）：

```bash
chmod +x <便携版文件>
./<便携版文件>
```

信创版 deb 内置 Peony（arm64）或 DDE（amd64）文件管理器插件；便携版不包含插件，
但同步、托盘与按需同步功能正常。

## 已验证环境

信创版（真机安装验证）：

| 系统 | CPU | 架构 | 验证内容 |
|---|---|---|---|
| 麒麟 V10 SP1 | 飞腾 D2000 | aarch64 | deb 安装、Peony 文件管理器集成、按需同步 |
| 麒麟 V10 SP1 | 麒麟 990 | aarch64 | deb 安装、wayland 会话显示、按需同步 |
| UOS 20 专业版 | 未记录 | x86_64 | deb 安装、DDE 文件管理器集成、按需同步 |

通用版：Ubuntu 26.04（x86_64）完成 deb / 便携版构建与运行验证；
aarch64 产物在 Ubuntu 22.04 环境构建（glibc 符号上限 2.34），真机验证待补。

> 安装通用版前请先 `sudo apt update`：Ubuntu 22.04 初始源里的 webkit2gtk-4.1 是 2.36，
> 低于 Tauri 2 要求的 2.41.90，升级到 jammy-updates（当前 2.50.4）才满足依赖。
> Debian 12 及更新的发行版默认即满足。

其它架构（如龙芯 loongarch64）尚未构建和验证。

## 从源码构建

构建统一在容器内进行，仓库目录不会被编译产物污染；工具链与 crate 缓存放在
`~/fn-sync-build/`，容器只在构建时启动。

```bash
# 通用版（宿主机需安装 mksquashfs 用于便携版拼装）
cd fn-sync-linux-generic
./debian-build.sh                    # amd64 deb
ARCH=aarch64 ./debian-build.sh       # arm64 deb
./scripts/build-appimage.sh          # amd64 便携版
ARCH=aarch64 ./scripts/build-appimage.sh

# 信创版
cd fn-sync-linux-xinchuang
./build-docker.sh          # x86_64 deb（含 DDE 插件）
./build-docker-arm64.sh    # aarch64 deb（含 Peony 插件）
./scripts/build-appimage.sh
./scripts/package-xinchuang.sh
```

版本号由上游版本号加构建日期自动生成（如 `0.2.3-20261201`），无需手工修改。
各构建容器的创建方式与依赖说明见 [`docs/BUILD.md`](docs/BUILD.md)；
版本发布流程与资产命名见 [`docs/PUBLISHING.md`](docs/PUBLISHING.md)。

## 项目结构

本仓库为 monorepo：

- `fn-sync-linux-generic/` — 通用版（Tauri 2）；
- `fn-sync-linux-xinchuang/` — 信创版（Tauri 1，面向麒麟 / UOS）；
- `docs/development/` — 开发过程记录（计划、审查、验证报告），非用户文档。

业务代码同源，差异只在框架胶水和平台集成。修改约定：业务修复先改一边，
再手工回灌另一边，避免两份漂移。当前需同步的关键文件：

1. `src-tauri/src/service/tasks.rs` — 按需同步空目录校验；
2. `src-tauri/src/tasks/ondemand/mod.rs` — 死挂载回收、多实例保护、挂载前空目录兜底；
3. `official-ui` CSS 字体栈与字号（跟随系统字体）。

构建输出放在 `~/fn-sync-build/`，不会进入仓库；`target/`、`node_modules/`、
`artifacts/` 中的二进制也一律不进 git。

## 已知限制

- 通用版的文件管理器角标与右键菜单依赖 `python3-nautilus`（Ubuntu 默认未安装，
  需 `sudo apt install python3-nautilus`），未安装时不影响同步功能；
- 按需同步依赖系统 FUSE 与 `fusermount3`；麒麟 134 等仅有 `fusermount` 的系统会自动回退；
- 协议为逆向所得，官方客户端更新后可能失效，需要重新抓包校准；
- 通用版 aarch64 与龙芯等架构尚缺真机验证；
- 非官方项目，不保证与官方客户端的行为完全一致。

## 反馈

欢迎通过 [Issues](https://github.com/xmlijian/fn-sync-linux-unofficial/issues) 反馈问题，
请附上系统版本、架构、安装包类型和相关日志（注意隐去 NAS 地址与账号信息）。

## 许可证

本项目代码以 [GPL-3.0](LICENSE) 发布。`official-ui/`、`icons/` 等来源于官方安装包的
资源不在此许可证覆盖范围内，权利归原权利人所有。
