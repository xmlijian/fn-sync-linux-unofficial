#!/usr/bin/env bash
# 构建通用版（Tauri 2 / webkit2gtk-4.1）便携版（AppImage）。
#
# 二进制由 debian-build.sh 在 ubuntu:22.04 容器里产出（glibc 2.35 基线），
# 这里只做 AppImage 拼装，在本机执行即可（需要 mksquashfs）。
#
# 用法:
#   ./scripts/build-appimage.sh              # 本机架构
#   ARCH=aarch64 ./scripts/build-appimage.sh # 指定架构
#   BIN=/path/to/binary ./scripts/build-appimage.sh  # 手动指定二进制
#
# 不使用 appimagetool/linuxdeploy：runtime（AppImageKit 官方）+ squashfs(xz) 拼装。
# 产物：artifacts/fn-sync-client-<版本号>-<构建日期>-amd64|arm64.AppImage（便携版）
# 文件名用 Debian 架构名，与 deb 保持一致；runtime 文件仍叫 runtime-x86_64 / runtime-aarch64。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD_ROOT="${FN_SYNC_BUILD_ROOT:-$HOME/fn-sync-build}"
VERSION="${VERSION:-0.2.3}"
# 与 deb 保持同一构建日期，便于对应同一批产物
REVISION="${REVISION:-$(date +%Y%m%d)}"
ARCH="${ARCH:-$(uname -m)}"
case "$ARCH" in
  x86_64|amd64) APPIMAGE_ARCH=x86_64; DEB_ARCH=amd64; DEFAULT_BIN="$BUILD_ROOT/generic-x86/target/release/fn-sync-client" ;;
  aarch64|arm64) APPIMAGE_ARCH=aarch64; DEB_ARCH=arm64; DEFAULT_BIN="$BUILD_ROOT/generic-arm64/target/release/fn-sync-client" ;;
  *) echo "不支持的架构: $ARCH（可用: x86_64, aarch64）" >&2; exit 2 ;;
esac
BIN="${BIN:-$DEFAULT_BIN}"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/fn-sync-appimage"

[ -x "$BIN" ] || { echo "缺少 $BIN，先执行: ./debian-build.sh" >&2; exit 2; }

mkdir -p "$CACHE" "$ROOT/artifacts"
if [ ! -s "$CACHE/runtime-$APPIMAGE_ARCH" ]; then
    curl -sL --max-time 120 -o "$CACHE/runtime-$APPIMAGE_ARCH" \
        "https://github.com/AppImage/AppImageKit/releases/download/continuous/runtime-$APPIMAGE_ARCH"
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
APPDIR="$WORK/AppDir"
mkdir -p "$APPDIR/usr/bin" \
         "$APPDIR/usr/share/applications" \
         "$APPDIR/usr/share/icons/hicolor/128x128/apps"

cp "$BIN" "$APPDIR/usr/bin/fn-sync-client"
cp "$ROOT/scripts/desktop/fnsync-ctl" "$APPDIR/usr/bin/fnsync-ctl"
cp "$ROOT/scripts/desktop/fnsync_ipc.py" "$APPDIR/usr/bin/fnsync_ipc.py"
chmod 755 "$APPDIR/usr/bin/fn-sync-client" "$APPDIR/usr/bin/fnsync-ctl"
cp "$ROOT/src-tauri/debian/fn-sync-client.desktop" "$APPDIR/usr/share/applications/"
cp "$ROOT/src-tauri/icons/128x128.png" "$APPDIR/usr/share/icons/hicolor/128x128/apps/fn-sync-client.png"
cp "$ROOT/src-tauri/debian/fn-sync-client.desktop" "$APPDIR/fn-sync-client.desktop"
ln -sf usr/share/icons/hicolor/128x128/apps/fn-sync-client.png "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<"EOF"
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
export PATH="$HERE/usr/bin:$PATH"
export APPDIR="$HERE"
exec "$HERE/usr/bin/fn-sync-client" "$@"
EOF
chmod 755 "$APPDIR/AppRun"

mksquashfs "$APPDIR" "$WORK/app.squashfs" -comp xz -noappend -no-progress -all-root >/dev/null

OUT="$ROOT/artifacts/fn-sync-client-${VERSION}-${REVISION}-${DEB_ARCH}.AppImage"
cat "$CACHE/runtime-$APPIMAGE_ARCH" "$WORK/app.squashfs" > "$OUT"
chmod 755 "$OUT"
echo "==> $OUT"
ls -lh "$OUT"
