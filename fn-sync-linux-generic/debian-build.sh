#!/usr/bin/env bash
# 通用版 deb 打包。
#
# 构建在 ubuntu:22.04 容器内完成，amd64 / aarch64 都落在 glibc 2.35 基线，
# 因此优先生成可在 Ubuntu 22.04+ / Debian 12+ 运行、同时依赖 webkit2gtk-4.1 的包。
# 容器常驻保留（工具链、crate 缓存都在里面），只在构建时启动。
#
# 用法:
#   ./debian-build.sh              # 本机架构
#   ARCH=aarch64 ./debian-build.sh # 指定架构
#
# 容器缺失时请参照 README 的「构建环境」小节创建，脚本不会自动重建。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BUILD_ROOT="${FN_SYNC_BUILD_ROOT:-$HOME/fn-sync-build}"
ARCH="${ARCH:-$(uname -m)}"

case "$ARCH" in
  x86_64|amd64) CONTAINER=build-generic-x86;   TARGET_HOST="$BUILD_ROOT/generic-x86/target" ;;
  aarch64|arm64) CONTAINER=build-generic-arm64; TARGET_HOST="$BUILD_ROOT/generic-arm64/target" ;;
  *) echo "不支持的架构: $ARCH（可用: x86_64, aarch64）" >&2; exit 2 ;;
esac

# deb 版本号：上游版本号 + 构建日期（如 0.2.3-20261201），日期递增便于升级
REVISION="${REVISION:-$(date +%Y%m%d)}"
GIT_HASH="${GIT_HASH:-$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo dev)}"
UG="$(id -u):$(id -g)"

docker inspect "$CONTAINER" >/dev/null 2>&1 || {
  echo "构建容器 $CONTAINER 不存在，请按 README「构建环境」小节创建后再试。" >&2
  exit 2
}
docker start "$CONTAINER" >/dev/null

run() { docker exec --user "$UG" "$CONTAINER" bash -c "export PATH=/opt/cargo/bin:\$PATH; cd /project/src-tauri && $*"; }

echo "==> cargo build --release（$ARCH / $CONTAINER）"
run "GIT_HASH=$GIT_HASH cargo build --release"
echo "==> cargo deb（版本 $REVISION）"
run "GIT_HASH=$GIT_HASH cargo deb --no-build --deb-revision '$REVISION' -Z gz"

echo "==> 产物"
ls -lh "$TARGET_HOST"/debian/*.deb
