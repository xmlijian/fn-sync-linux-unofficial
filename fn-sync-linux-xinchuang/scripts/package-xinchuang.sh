#!/usr/bin/env bash
# 把信创版（麒麟/UOS）的 deb、便携版与校验和汇总到 artifacts/信创版/，
# 便于整目录上传/分发。
#
# 交付文件名使用「xinchuang_」前缀，便于用户一眼区分（与通用版同批发布时
# 不会重名）；包内 Debian 版本为 ${VERSION}-${REVISION}，日期递增便于升级。
#
# 前置：./build-docker.sh（amd64）、./build-docker-arm64.sh（arm64）、
#       ./scripts/build-appimage.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD_ROOT="${FN_SYNC_BUILD_ROOT:-$HOME/fn-sync-build}"
OUT="$ROOT/artifacts/信创版"
VERSION="${VERSION:-0.2.3}"
# 与 deb / 便携版保持同一构建日期
REVISION="${REVISION:-$(date +%Y%m%d)}"

X86_DEB="$BUILD_ROOT/xc-x86/target/debian/fn-sync-client_${VERSION}-${REVISION}_amd64.deb"
ARM_DEB="$BUILD_ROOT/xc-arm64/target/debian/fn-sync-client_${VERSION}-${REVISION}_arm64.deb"
X86_APPIMAGE="$ROOT/artifacts/fn-sync-client-${VERSION}-${REVISION}-x86_64.AppImage"
ARM_APPIMAGE="$ROOT/artifacts/fn-sync-client-${VERSION}-${REVISION}-aarch64.AppImage"

mkdir -p "$OUT"

# 先清理上一版的交付文件，避免新旧混在一起
find "$OUT" -maxdepth 1 -type f \( -name 'xinchuang_fn-sync-client*' -o -name 'fn-sync-client*' \) -delete 2>/dev/null || true

pairs=(
    "$X86_DEB:xinchuang_fn-sync-client_${VERSION}-${REVISION}_amd64.deb"
    "$ARM_DEB:xinchuang_fn-sync-client_${VERSION}-${REVISION}_arm64.deb"
    "$X86_APPIMAGE:xinchuang_fn-sync-client-${VERSION}-${REVISION}-x86_64.AppImage"
    "$ARM_APPIMAGE:xinchuang_fn-sync-client-${VERSION}-${REVISION}-aarch64.AppImage"
)
for pair in "${pairs[@]}"; do
    src="${pair%%:*}"
    dst="${pair#*:}"
    if [ ! -f "$src" ]; then
        echo "缺少 $src（先构建对应架构的包）" >&2
        exit 2
    fi
    cp -f "$src" "$OUT/$dst"
done

(cd "$OUT" && sha256sum ./*.deb ./*.AppImage > SHA256SUMS.txt)

echo "==> artifacts/信创版/"
ls -lh "$OUT"
