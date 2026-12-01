#!/usr/bin/env bash
# 信创版 x86_64（UOS 20 / DDE）构建。
#
# 在常驻容器 build-xc-x86（debian:buster / glibc 2.28）里编译，产物可在
# UOS 20（glibc 2.28）与麒麟 V10 SP1（glibc 2.31）上运行。
# 容器只在构建时启动；工具链与 crate 缓存在宿主机 ~/fn-sync-build/xc-x86。
#
# 用法:
#   ./build-docker.sh          # release + deb（含 DDE 插件）
#   ./build-docker.sh test     # 先跑单元测试再构建
#   ./build-docker.sh shell    # 进入容器
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BUILD_ROOT="${FN_SYNC_BUILD_ROOT:-$HOME/fn-sync-build}"
CONTAINER="${CONTAINER:-build-xc-x86}"
TARGET_HOST="$BUILD_ROOT/xc-x86/target"
# deb 版本号：上游版本号 + 构建日期（如 0.2.3-20261201）
REVISION="${REVISION:-$(date +%Y%m%d)}"
GIT_HASH="${GIT_HASH:-$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo dev)}"
UG="$(id -u):$(id -g)"

docker inspect "$CONTAINER" >/dev/null 2>&1 || {
  echo "构建容器 $CONTAINER 不存在，请按 README「构建环境」小节创建后再试。" >&2
  exit 2
}
docker start "$CONTAINER" >/dev/null

run() { docker exec --user "$UG" "$CONTAINER" bash -c "export PATH=/opt/cargo/bin:\$PATH; cd /project/src-tauri && $*"; }

# DDE 插件：优先用预编译产物；没有则尝试在容器内编译（需要目标机的 libdfm-extension）
ensure_dde_plugin() {
  local so="$ROOT/plugins/dde/build/libfnsync-dde.so"
  [ -f "$so" ] && return 0
  if [ -f "$BUILD_ROOT/prebuilt/libfnsync-dde.so" ]; then
    mkdir -p "$ROOT/plugins/dde/build"
    cp "$BUILD_ROOT/prebuilt/libfnsync-dde.so" "$so"
    echo "==> 使用预编译 DDE 插件"
    return 0
  fi
  echo "==> 容器内编译 DDE 插件"
  "$ROOT/scripts/build-dde-plugin.sh"
}

case "${1:-build}" in
  shell)
    docker exec -it --user "$UG" "$CONTAINER" bash -c 'export PATH=/opt/cargo/bin:$PATH; cd /project/src-tauri; exec bash'
    ;;
  test)
    run "GIT_HASH=$GIT_HASH cargo test --release 2>&1 | tail -25"
    ;&
  build)
    ensure_dde_plugin
    echo "==> cargo build --release"
    run "GIT_HASH=$GIT_HASH cargo build --release"
    echo "==> cargo deb（版本 $REVISION，variant dde）"
    run "GIT_HASH=$GIT_HASH cargo deb --no-build --variant dde --deb-revision '$REVISION' -Z gz"
    echo "==> 产物"
    ls -lh "$TARGET_HOST"/debian/*_amd64.deb
    echo "==> glibc 符号上限（必须 <= 2.28）"
    objdump -T "$TARGET_HOST/release/fn-sync-client" | grep -oP 'GLIBC_[0-9.]+' | sort -Vu | tail -1
    ;;
  *)
    echo "未知参数: $1 (可用: build|test|shell)" >&2
    exit 2
    ;;
esac
