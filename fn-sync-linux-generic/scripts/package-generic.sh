#!/usr/bin/env bash
# 把新系统版（Tauri 2 / webkit2gtk-4.1）的 deb、AppImage、校验和与发布说明
# 汇总到 artifacts/新系统版/，便于整目录上传/分发。
#
# 版本命名：包内版本 = 上游 0.2.3 + 构建日期（如 0.2.3-20261202），deb 与 AppImage
# 用同一套版本号和同一套 Debian 架构名（amd64 / arm64）。
#
# 前置：./build-docker.sh（amd64）、./build-docker-arm64.sh（arm64）、
#       ./scripts/build-appimage.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$ROOT/artifacts"
OUT="$SRC/新系统版"
VERSION="${VERSION:-0.2.3}"
REVISION="${REVISION:-$(date +%Y%m%d)}"
DEBDIR="$ROOT/src-tauri/target/debian"
# arm64 用独立构建目录（两个架构都是本机构建，共用 target/release 会互相覆盖）
DEBDIR_ARM64="$ROOT/src-tauri/target-arm64/debian"

mkdir -p "$OUT"

for name in \
    "fn-sync-client_${VERSION}-${REVISION}_amd64.deb" \
    "fn-sync-client_${VERSION}-${REVISION}_arm64.deb" \
    "fn-sync-client-${VERSION}-${REVISION}-amd64.AppImage" \
    "fn-sync-client-${VERSION}-${REVISION}-arm64.AppImage"; do
    case "$name" in
        *_arm64.deb) src="$DEBDIR_ARM64/$name" ;;
        *.deb)     src="$DEBDIR/$name" ;;
        *.AppImage) src="$SRC/$name" ;;
    esac
    if [ ! -f "$src" ]; then
        echo "缺少 $src（先构建对应架构的包）" >&2
        exit 2
    fi
    cp -f "$src" "$OUT/$name"
done

(cd "$OUT" && sha256sum ./*.deb ./*.AppImage > SHA256SUMS.txt)
cp -f "$ROOT/社区发布说明.md" "$OUT/"

echo "==> artifacts/新系统版/"
ls -lh "$OUT"
