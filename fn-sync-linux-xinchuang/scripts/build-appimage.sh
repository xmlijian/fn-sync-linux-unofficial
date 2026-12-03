#!/usr/bin/env bash
# 构建信创版（Tauri 1 / webkit2gtk-4.0）便携版（AppImage）：x86_64 与 aarch64。
#
# 便携版是用户态单文件，不安装 Peony/DDE 文件管理器插件，所以没有右键菜单和
# 状态角标（同步、托盘、按需同步正常）。运行依赖系统自带的
# libwebkit2gtk-4.0 / libgtk-3 / libsoup2.4 / fuse。
#
# 二进制由 build-docker.sh / build-docker-arm64.sh 产出；这里只在本机做 AppImage
# 拼装（需要 mksquashfs），不依赖容器。
#
# 不使用 appimagetool/linuxdeploy，直接按 AppImage 规范拼装：
#   runtime（AppImageKit 官方 release）+ squashfs（mksquashfs）
#
# 产物：artifacts/fn-sync-client-<版本号>-<构建日期>-amd64|arm64.AppImage（便携版）
# 文件名用 Debian 架构名，与 deb 保持一致；runtime 文件仍叫 runtime-x86_64 / runtime-aarch64。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD_ROOT="${FN_SYNC_BUILD_ROOT:-$HOME/fn-sync-build}"
VERSION="${VERSION:-0.2.3}"
# 与 deb 保持同一构建日期，便于对应同一批产物
REVISION="${REVISION:-$(date +%Y%m%d)}"

X86_BIN="${X86_BIN:-$BUILD_ROOT/xc-x86/target/release/fn-sync-client}"
ARM_BIN="${ARM_BIN:-$BUILD_ROOT/xc-arm64/target/aarch64-unknown-linux-gnu/release/fn-sync-client}"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/fn-sync-appimage"

command -v mksquashfs >/dev/null || { echo "缺少 mksquashfs（安装 squashfs-tools）" >&2; exit 2; }

mkdir -p "$CACHE" "$ROOT/artifacts"
for a in x86_64 aarch64; do
    if [ ! -s "$CACHE/runtime-$a" ]; then
        curl -sL --max-time 120 -o "$CACHE/runtime-$a" \
            "https://github.com/AppImage/AppImageKit/releases/download/continuous/runtime-$a"
    fi
done

SRC="$ROOT/scripts/desktop"
DESKTOP="$ROOT/src-tauri/debian/fn-sync-client.desktop"
ICON="$ROOT/src-tauri/icons/128x128.png"

build_one() {
    local arch="$1" binary="$2" deb_arch="$3"
    echo "==> AppImage $deb_arch（runtime $arch）"
    [ -x "$binary" ] || { echo "缺少 $arch 的 release 二进制：$binary（先跑构建脚本）" >&2; exit 2; }

    local work
    work="$(mktemp -d)"
    local appdir="$work/AppDir"
    mkdir -p "$appdir/usr/bin" \
             "$appdir/usr/share/applications" \
             "$appdir/usr/share/icons/hicolor/128x128/apps"

    cp "$binary" "$appdir/usr/bin/fn-sync-client"
    chmod 755 "$appdir/usr/bin/fn-sync-client"
    cp "$SRC/fnsync-ctl" "$appdir/usr/bin/fnsync-ctl"
    chmod 755 "$appdir/usr/bin/fnsync-ctl"
    # ctl 会从自己所在目录 import fnsync_ipc，放同目录即可。
    cp "$SRC/fnsync_ipc.py" "$appdir/usr/bin/fnsync_ipc.py"
    cp "$DESKTOP" "$appdir/usr/share/applications/"
    cp "$ICON" "$appdir/usr/share/icons/hicolor/128x128/apps/fn-sync-client.png"
    cp "$DESKTOP" "$appdir/fn-sync-client.desktop"
    ln -sf usr/share/icons/hicolor/128x128/apps/fn-sync-client.png "$appdir/.DirIcon"

    cat > "$appdir/AppRun" <<"EOF"
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
export PATH="$HERE/usr/bin:$PATH"
export APPDIR="$HERE"
exec "$HERE/usr/bin/fn-sync-client" "$@"
EOF
    chmod 755 "$appdir/AppRun"

    # AppImage 官方 runtime 只认 xz/zlib（不认 squashfs 的 legacy lzma），用 xz。
    mksquashfs "$appdir" "$work/out.squashfs" -comp xz -noappend -no-progress -all-root >/dev/null

    local out="$ROOT/artifacts/fn-sync-client-${VERSION}-${REVISION}-${deb_arch}.AppImage"
    cat "$CACHE/runtime-$arch" "$work/out.squashfs" > "$out"
    chmod 755 "$out"
    rm -rf "$work"
    echo "    -> $out ($(du -h "$out" | cut -f1))"
}

build_one x86_64  "$X86_BIN"  amd64
build_one aarch64 "$ARM_BIN" arm64

echo "==> 产物"
ls -lh "$ROOT"/artifacts/*.AppImage
