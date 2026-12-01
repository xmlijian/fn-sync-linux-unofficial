#!/usr/bin/env bash
# 在常驻交叉编译容器 xinchuang-arm 里构建 aarch64 版本（麒麟 V10 SP1 飞腾/麒麟990 等）。
# 容器里已经装好：aarch64-linux-gnu 交叉工具链、arm64 sysroot(/opt/sysroot)、
# rustup + aarch64 target、cargo-deb 和 crates 缓存。直接复用，不重建镜像、不重建容器。
#
#   docker start xinchuang-arm
#   docker exec -it xinchuang-arm bash       # 手动进入排查
#
# 用法:
# ./build-docker-arm64.sh          # 构建 release + deb
#   ./build-docker-arm64.sh test     # 先跑单元测试再构建
#   ./build-docker-arm64.sh shell    # 进入容器
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
CONTAINER="${CONTAINER:-xinchuang-arm}"
TARGET=aarch64-unknown-linux-gnu
# deb 版本号：上游版本号 + 构建日期（如 0.2.3-20261201）
REVISION="${REVISION:-$(date +%Y%m%d)}"
GIT_HASH="${GIT_HASH:-dev}"

docker start "$CONTAINER" >/dev/null

# gdk-pixbuf 的 pkg-config 在 Requires.private 里依赖 shared-mime-info，
# 但它是纯数据包、没有库文件，交叉 sysroot 里通常不带 .pc。补一个桩，
# 否则 gdk-pixbuf-sys / gdk-sys 的构建脚本会直接失败。
docker exec "$CONTAINER" bash -lc '
  f=/opt/sysroot/usr/share/pkgconfig/shared-mime-info.pc
  [ -f "$f" ] || cat > "$f" <<EOF
Name: shared-mime-info
Description: Shared MIME info (data only, stub for cross build)
Version: 1.10
EOF
' >/dev/null

# sysroot 由目标机文件打包而来，部分 .so 是指向 /lib、/usr/lib 的绝对符号链接，
# 在容器内会失效，导致链接器退回静态库（libpthread.a 非 PIC，cdylib 链接失败）。
# 这里把指向 sysroot 里确实存在的目标的绝对链接改写为 sysroot 内路径。
docker exec "$CONTAINER" bash -lc '
  find /opt/sysroot -xtype l 2>/dev/null | while read -r link; do
    tgt=$(readlink "$link")
    case "$tgt" in
      /opt/sysroot/*) new="$tgt" ;;
      /*) new="/opt/sysroot$tgt" ;;
      *) continue ;;
    esac
    [ -e "$new" ] && ln -sfn "$new" "$link"
  done
' >/dev/null

# 交叉链接必须让 aarch64-linux-gnu-gcc 使用容器内 sysroot，否则 ld 会报
# "cannot find /lib/aarch64-linux-gnu/libc.so.6 inside /"。容器重建后
# /root/.cargo/config.toml 会丢失，这里幂等写入。
docker exec "$CONTAINER" bash -lc '
  cfg=/root/.cargo/config.toml
  grep -q "sysroot=/opt/sysroot" "$cfg" 2>/dev/null && exit 0
  cat > "$cfg" <<EOF
[source.crates-io]
replace-with = "ustc"

[source.ustc]
registry = "sparse+https://mirrors.ustc.edu.cn/crates.io-index/"

[target.aarch64-unknown-linux-gnu]
linker = "aarch64-linux-gnu-gcc"
rustflags = ["-C", "link-arg=--sysroot=/opt/sysroot"]
EOF
' >/dev/null

run() {
  docker exec "$CONTAINER" bash -lc "export PATH=/root/.cargo/bin:\$PATH \
    PKG_CONFIG_SYSROOT_DIR=/opt/sysroot \
    PKG_CONFIG_LIBDIR=/opt/sysroot/usr/lib/aarch64-linux-gnu/pkgconfig:/opt/sysroot/usr/share/pkgconfig \
    PKG_CONFIG_ALLOW_CROSS=1; cd /project/src-tauri; $*"
}

case "${1:-build}" in
  shell)
    docker exec -it "$CONTAINER" bash -lc 'export PATH=/root/.cargo/bin:$PATH; cd /project/src-tauri; exec bash'
    ;;
  test)
    run "GIT_HASH=$GIT_HASH cargo test --release --target $TARGET --lib 2>&1 | tail -20"
    ;&
  build)
    echo "==> Peony 文件管理器插件（右键菜单 + 状态角标）"
    "$ROOT/scripts/build-peony-plugin.sh"
    echo "==> cargo build --release --target $TARGET"
    run "GIT_HASH=$GIT_HASH cargo build --release --target $TARGET 2>&1 | tail -10"
    echo "==> cargo deb（revision $REVISION，variant peony）"
    run "GIT_HASH=$GIT_HASH cargo deb --no-build --target $TARGET --variant peony --deb-revision $REVISION -Z gz"
    echo "==> 产物"
    ls -la "$ROOT"/src-tauri/target/debian/*_arm64.deb
    echo "==> glibc 符号上限（必须 <= 2.28）"
    run "aarch64-linux-gnu-objdump -T target/$TARGET/release/fn-sync-client \
      | grep -oP 'GLIBC_[0-9.]+' | sort -Vu | tail -1"
    ;;
  *)
    echo "未知参数: $1 (可用: build|test|shell)" >&2
    exit 2
    ;;
esac
