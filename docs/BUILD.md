# 构建环境

两个版本的编译都在容器里进行，原因各不相同：

- **通用版**：需要 Ubuntu 22.04 的 glibc 2.35 / webkit2gtk-4.1 作为基线。直接在较新的
  宿主机编译会带上 glibc 2.39 的符号，导致 Ubuntu 22.04 无法运行。
- **信创版**：需要 glibc 2.28（debian:buster）与 arm64 sysroot，产物才能在 UOS 20 与
  麒麟 V10 SP1 上运行。

约定：

- 仓库目录只读源码，编译产物写到 `~/fn-sync-build/<变体>/target`，不污染 git 工作区；
- 工具链与 crate 缓存放 `~/fn-sync-build/<变体>/{cargo,rustup}`，重建容器不会丢；
- 容器常驻，**只在构建时启动**（构建脚本会自动 `docker start`）；容器不存在时脚本会
  提示按本文档创建，不会自行重建。

## 目录布局

```
~/fn-sync-build/
├── generic-x86/      # 通用版 amd64：ubuntu:22.04 + webkit2gtk-4.1-dev
│   ├── cargo/ rustup/ target/
├── generic-arm64/    # 通用版 arm64：同上（原生 arm64 容器，qemu 模拟）
├── xc-x86/           # 信创版 amd64：debian:buster + glibc 2.28
├── xc-arm64/         # 信创版 arm64：debian:buster + aarch64 交叉工具链 + /opt/sysroot
└── prebuilt/         # 文件管理器插件预编译产物（Peony / DDE）
```

可用 `FN_SYNC_BUILD_ROOT` 覆盖根目录。

## 容器

| 容器 | 镜像 | 用途 |
|---|---|---|
| `build-generic-x86` | `fn-t2-x86-deps` | 通用版 amd64 |
| `build-generic-arm64` | `fn-t2-arm64-deps` | 通用版 arm64 |
| `build-xc-x86` | `fn-t1-base` | 信创版 amd64（DDE 插件） |
| `build-xc-arm64` | `fn-t1-arm64-build` | 信创版 arm64（Peony 插件） |

四个容器都以 root 常驻（`sleep infinity`），构建时用 `docker exec --user $(id -u):$(id -g)`
执行，这样产物归当前用户所有，不需要 sudo。

## 创建容器

以通用版 amd64 为例（其余三个把镜像、目录名、源码路径换掉即可）：

```bash
B=$HOME/fn-sync-build
REPO=$PWD/fn-sync-linux-generic

docker run -d --name build-generic-x86 --platform linux/amd64 \
  -w /project/src-tauri \
  -e CARGO_HOME=/opt/cargo -e RUSTUP_HOME=/opt/rustup \
  -e CARGO_TARGET_DIR=/project/src-tauri/target \
  -v "$REPO":/project \
  -v "$B/generic-x86/cargo":/opt/cargo \
  -v "$B/generic-x86/rustup":/opt/rustup \
  -v "$B/generic-x86/target":/project/src-tauri/target \
  ubuntu:22.04 sleep infinity
```

安装依赖与 Rust（以通用版 amd64 为例）：

```bash
docker exec build-generic-x86 bash -c '
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends \
    build-essential pkg-config curl file ca-certificates xz-utils \
    libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
    libayatana-appindicator3-dev librsvg2-dev libssl-dev libxdo-dev \
    fuse3 libfuse3-dev libfuse-dev
  export CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup
  curl -sSf -o /tmp/rustup-init https://mirrors.ustc.edu.cn/rust-static/rustup/dist/x86_64-unknown-linux-gnu/rustup-init
  chmod +x /tmp/rustup-init && /tmp/rustup-init -y --default-toolchain stable --profile minimal --no-modify-path
  /opt/cargo/bin/cargo install cargo-deb --locked
'
```

装完后可以用 `docker commit build-generic-x86 fn-t2-x86-deps` 保存成镜像，下次直接
`docker run ... fn-t2-x86-deps` 免去重装。

## 信创版 arm64 的额外要求

`build-xc-arm64` 需要 `/opt/sysroot`（来自目标机的 arm64 运行库与开发文件）。
`build-docker-arm64.sh` 在每次构建前会幂等地修三处环境：

1. 补 `shared-mime-info.pc` 桩（纯数据包，交叉 sysroot 通常不带）；
2. 修复 sysroot 内指向 `/lib` 的失效绝对符号链接（否则链接器退回非 PIC 静态库）；
3. 在 `$CARGO_HOME/config.toml` 写入 `--sysroot=/opt/sysroot` 链接参数。

## 文件管理器插件

Peony / DDE 插件依赖目标系统的私有头文件与 `libdfm-extension`，无法在普通容器里凭空编译。
构建脚本会优先使用 `~/fn-sync-build/prebuilt/` 下的预编译 `.so`；找不到时才尝试在容器内
编译（需要事先把目标机的库放进容器 `/opt/uos-dfm/lib`）。

## 便携版

AppImage 只做拼装，在宿主机执行即可，需要 `mksquashfs`（`squashfs-tools` 包）。
二进制由对应架构的构建脚本产出。
