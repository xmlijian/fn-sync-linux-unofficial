#!/usr/bin/env bash
# 信创版 aarch64（麒麟 V10 SP1 飞腾 / 麒麟990）构建。
#
# 在常驻交叉容器 build-xc-arm64（debian:buster / glibc 2.28 + arm64 sysroot）里
# 编译，产物面向麒麟 V10 SP1（glibc 2.31）。容器只在构建时启动；
# 工具链与 crate 缓存在宿主机 ~/fn-sync-build/xc-arm64。
#
# 用法:
#   ./build-docker-arm64.sh          # release + deb（含 Peony 插件）
#   ./build-docker-arm64.sh test     # 先跑单元测试再构建
#   ./build-docker-arm64.sh shell    # 进入容器
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BUILD_ROOT="${FN_SYNC_BUILD_ROOT:-$HOME/fn-sync-build}"
CONTAINER="${CONTAINER:-build-xc-arm64}"
TARGET=aarch64-unknown-linux-gnu
TARGET_HOST="$BUILD_ROOT/xc-arm64/target"
# deb 版本号：上游版本号 + 构建日期（如 0.2.3-20261201）
REVISION="${REVISION:-$(date +%Y%m%d)}"
GIT_HASH="${GIT_HASH:-$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo dev)}"
UG="$(id -u):$(id -g)"

docker inspect "$CONTAINER" >/dev/null 2>&1 || {
  echo "构建容器 $CONTAINER 不存在，请按 README「构建环境」小节创建后再试。" >&2
  exit 2
}
docker start "$CONTAINER" >/dev/null

# 交叉构建的三处环境修复（幂等）。需要写 /opt，故不带 --user。
docker exec "$CONTAINER" bash -c '
# 1) gdk-pixbuf 的 pkg-config 在 Requires.private 依赖 shared-mime-info（纯数据包），
#    交叉 sysroot 通常不带该 .pc；补桩，否则 gdk-sys 构建脚本直接失败。
f=/opt/sysroot/usr/share/pkgconfig/shared-mime-info.pc
[ -f "$f" ] || printf "Name: shared-mime-info\nDescription: Shared MIME info (data only, stub for cross build)\nVersion: 1.10\n" > "$f"

# 2) sysroot 里部分 .so 是指向 /lib 的绝对链接，容器内失效会让链接器退回非 PIC 的
#    静态库（libpthread.a），cdylib 链接失败。改写为 sysroot 内路径。
find /opt/sysroot -xtype l 2>/dev/null | while read -r link; do
  tgt=$(readlink "$link")
  case "$tgt" in
    /opt/sysroot/*) new="$tgt" ;;
    /*) new="/opt/sysroot$tgt" ;;
    *) continue ;;
  esac
  [ -e "$new" ] && ln -sfn "$new" "$link"
done

# 3) 链接必须带 --sysroot，否则 ld 报 "cannot find /lib/aarch64-linux-gnu/libc.so.6 inside /"。
cfg=/opt/cargo/config.toml
grep -q "sysroot=/opt/sysroot" "$cfg" 2>/dev/null || cat > "$cfg" <<EOF
[source.crates-io]
replace-with = "ustc"

[source.ustc]
registry = "sparse+https://mirrors.ustc.edu.cn/crates.io-index/"

[target.aarch64-unknown-linux-gnu]
linker = "aarch64-linux-gnu-gcc"
rustflags = ["-C", "link-arg=--sysroot=/opt/sysroot"]
EOF
' >/dev/null

run() { docker exec --user "$UG" "$CONTAINER" bash -c "export PATH=/opt/cargo/bin:\$PATH; cd /project/src-tauri && $*"; }

# Peony 插件：优先用预编译产物；没有则尝试在容器内编译（需要目标机的 Peony 头文件）
ensure_peony_plugin() {
  local d="$ROOT/plugins/peony/build"
  if [ -f "$d/libfnsync-peony-menu.so" ] && [ -f "$d/libfnsync-peony-emblem.so" ]; then
    return 0
  fi
  if [ -f "$BUILD_ROOT/prebuilt/libfnsync-peony-menu.so" ]; then
    mkdir -p "$d"
    cp "$BUILD_ROOT/prebuilt/libfnsync-peony-menu.so" "$BUILD_ROOT/prebuilt/libfnsync-peony-emblem.so" "$d/"
    echo "==> 使用预编译 Peony 插件"
    return 0
  fi
  echo "==> 容器内编译 Peony 插件"
  "$ROOT/scripts/build-peony-plugin.sh"
}

case "${1:-build}" in
  shell)
    docker exec -it --user "$UG" "$CONTAINER" bash -c 'export PATH=/opt/cargo/bin:$PATH; cd /project/src-tauri; exec bash'
    ;;
  test)
    run "GIT_HASH=$GIT_HASH cargo test --release --target $TARGET --lib 2>&1 | tail -20"
    ;&
  build)
    ensure_peony_plugin
    echo "==> cargo build --release --target $TARGET"
    run "GIT_HASH=$GIT_HASH cargo build --release --target $TARGET"
    echo "==> cargo deb（版本 $REVISION，variant peony）"
    run "GIT_HASH=$GIT_HASH cargo deb --no-build --target $TARGET --variant peony --deb-revision '$REVISION' -Z gz"
    echo "==> 产物"
    ls -lh "$TARGET_HOST"/debian/*_arm64.deb
    echo "==> glibc 符号上限（必须 <= 2.28）"
    aarch64-linux-gnu-objdump -T "$TARGET_HOST/$TARGET/release/fn-sync-client" 2>/dev/null \
      | grep -oP 'GLIBC_[0-9.]+' | sort -Vu | tail -1 || true
    ;;
  *)
    echo "未知参数: $1 (可用: build|test|shell)" >&2
    exit 2
    ;;
esac
