# 发布流程

## 仓库定位

非官方 Linux 客户端，包含通用版（Tauri 2 / webkit2gtk-4.1）与信创版
（Tauri 1 / webkit2gtk-4.0）两个交付版本。仓库已公开（GPL-3.0），每次发布前
仍按文末的检查清单复核。

## 版本与 tag

- 包内版本号 = 上游官方客户端版本号 + 构建日期（如 `0.2.3-20261201`），日期由构建脚本
  自动取当天日期，日期递增即可覆盖升级；
- Release 的 tag 统一使用上游版本号（当前 `v0.2.3`）；
- 一个 Release 挂全部资产，用户按系统选择。以本次 `v0.2.3`（构建日期 20261201）为例：

| 资产 | 对应版本 | 系统 |
|---|---|---|
| `fn-sync-client_0.2.3-20261201_amd64.deb` | 通用版 | Ubuntu 22.04+ / Debian 12+（amd64，glibc ≥ 2.34） |
| `fn-sync-client_0.2.3-20261201_arm64.deb` | 通用版 | Ubuntu 22.04+ / Debian 12+（aarch64，glibc ≥ 2.34） |
| `fn-sync-client-0.2.3-20261201-x86_64.AppImage` | 通用版 | 便携版（x86_64） |
| `fn-sync-client-0.2.3-20261201-aarch64.AppImage` | 通用版 | 便携版（aarch64） |
| `xinchuang_fn-sync-client_0.2.3-20261201_amd64.deb` | 信创版 | 麒麟 V10 / UOS（x86_64） |
| `xinchuang_fn-sync-client_0.2.3-20261201_arm64.deb` | 信创版 | 麒麟 V10 / UOS（aarch64） |
| `xinchuang_fn-sync-client-0.2.3-20261201-x86_64.AppImage` | 信创版 | 便携版（x86_64） |
| `xinchuang_fn-sync-client-0.2.3-20261201-aarch64.AppImage` | 信创版 | 便携版（aarch64） |
| `SHA256SUMS.txt` | 全部 | 校验文件 |

下次发布时，把上表中的 `0.2.3` 换成新的上游版本号、`20261201` 换成实际构建日期即可。

## 发布步骤

1. 在对应目录构建（容器由构建脚本按需启动，环境说明见 [`BUILD.md`](BUILD.md)）：
   通用版 `cd fn-sync-linux-generic && ./debian-build.sh && ARCH=aarch64 ./debian-build.sh
   && ./scripts/build-appimage.sh && ARCH=aarch64 ./scripts/build-appimage.sh`；
   信创版 `cd fn-sync-linux-xinchuang && ./build-docker.sh && ./build-docker-arm64.sh
   && ./scripts/build-appimage.sh && ./scripts/package-xinchuang.sh`。
2. 在交付目录生成校验和：`sha256sum * > SHA256SUMS.txt`。
3. 打 tag 并推送：`git tag -a v0.2.3 -m "v0.2.3" && git push origin v0.2.3`。
4. 创建 Release：

   ```bash
   gh release create v0.2.3 \
     --title "v0.2.3" \
     --notes-file docs/release-notes/v0.2.3.md \
     <各交付产物路径...>
   ```

5. 发布后在 README 中更新下载指引。

> 信创版 docker 构建耗时较长，当前采用手动构建与上传，未接入 GitHub Actions。

## 日常同步约定

两个版本在同一仓库内，业务修复先改一边，再手工回灌另一边，提交时同时说明
影响范围。重点同步文件见根 README 的「两份代码的关系」。

## 公开发布检查清单

- [x] 根 README 顶部保留非官方声明；
- [x] 补充 LICENSE（GPL-3.0，2026-11-26）；
- [ ] 确认 `official-ui/`、`icons/` 的保留决定（当前保留，来源为官方安装包，
      已知的未决合规项，见根 README 声明）；
- [x] 确认 Release 资产中不含个人 NAS 地址、账号、token 等调试残留；
- [x] 确认 `.omc/`、`.omx/`、日志、抓包结果未进入 git（已在 `.gitignore` 中忽略）；
- [x] `protocol-docs/` 不再展示签名常量明文，改为指向源码常量定义。
