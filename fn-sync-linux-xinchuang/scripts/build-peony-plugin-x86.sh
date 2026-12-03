#!/usr/bin/env bash
# 构建麒麟 Peony 文件管理器插件（x86_64）：
#   右键菜单（下载/释放/始终保留/取消保留）+ 文件状态角标。
#
# 为什么需要这个脚本：x86_64 上既有 UOS（DDE）也有麒麟（Peony）。以前 amd64 包
# 只带 DDE 扩展，麒麟 x86_64 的 Peony 完全不加载，右键菜单和角标都不出现
# （实测 139：麒麟 V10 SP1 + Peony 3.25 + libpeony3）。
#
# 与 build-peony-plugin.sh（aarch64）的区别只有工具链与目标架构：
# 用容器自带的 g++ 原生编译，头文件/库仍取麒麟官方源里的 **amd64** 包，
# 沿用 Qt 5.12.12 构建（麒麟各批次的 Qt 5.12/5.15 都能加载，反向不行）。
#
# 前置：容器里 /project 指向本仓库根目录，并可用 apt 安装 g++。
# 产物：plugins/peony/build-x86_64/libfnsync-peony-{menu,emblem}.so
#
# 用法：
#   ./scripts/build-peony-plugin-x86.sh
#   CONTAINER=build-xc-x86 ./scripts/build-peony-plugin-x86.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CONTAINER="${CONTAINER:-build-xc-x86}"

docker start "$CONTAINER" >/dev/null 2>&1 || true
docker inspect "$CONTAINER" >/dev/null 2>&1 || {
    echo "容器 $CONTAINER 不存在（需要 /project -> $ROOT 的构建容器）" >&2
    exit 2
}

docker exec -e ROOT="$ROOT" "$CONTAINER" bash -lc '
set -e
export PATH=/usr/local/bin:/usr/bin:/bin:$PATH

command -v g++ >/dev/null || apt-get install -y --no-install-recommends g++ >/dev/null 2>&1
command -v curl >/dev/null || apt-get install -y --no-install-recommends curl >/dev/null 2>&1

QT=/opt/kylin64/qt512
PE=/opt/kylin64/peony
REPO="http://archive.kylinos.cn/kylin/KYLIN-ALL/pool/main"
QTV="5.12.12+dfsg-0kylin1k1.71update6fix0.1"
PV="3.20.4.14-0k3.13update1.7"

fetch_deb() { # $1=url $2=dest
    local url="$1" dest="$2" marker
    marker="$dest/.ok-$(basename "$url" .deb)"
    mkdir -p "$dest"
    [ -e "$marker" ] && return 0
    curl -s -o /tmp/pkg.deb "$url"
    dpkg-deb -x /tmp/pkg.deb "$dest"
    touch "$marker"
}

# Qt 5.12.12（麒麟 KYLIN-ALL amd64）：开发头文件 + moc（dev-tools）+ 链接用运行库
fetch_deb "$REPO/q/qtbase-opensource-src/qtbase5-dev_${QTV}_amd64.deb" "$QT"
fetch_deb "$REPO/q/qtbase-opensource-src/qtbase5-dev-tools_${QTV}_amd64.deb" "$QT"
for p in libqt5core5a libqt5gui5 libqt5widgets5 libqt5network5; do
    fetch_deb "$REPO/q/qtbase-opensource-src/${p}_${QTV}_amd64.deb" "$QT"
done
# Peony 3.20.4 接口头文件与运行时库（链接用）
fetch_deb "$REPO/p/peony/libpeony-dev_${PV}_amd64.deb" "$PE"
fetch_deb "$REPO/p/peony/libpeony3_${PV}_amd64.deb" "$PE"

SRC=/project/plugins/peony
B="$SRC/build-x86_64"
rm -rf "$B"
mkdir -p "$B"

QTINC="$QT/usr/include/x86_64-linux-gnu/qt5"
INCLUDES="-I$SRC -I$PE/usr/include/peony-qt -I$QTINC -I$QTINC/QtCore -I$QTINC/QtGui -I$QTINC/QtWidgets -I$QTINC/QtNetwork"
CXX="g++ -std=c++14 -O2 -fPIC -Wall -Wextra -Wno-unused-parameter $INCLUDES"
LDFLAGS="-shared -Wl,-rpath-link=$QT/usr/lib/x86_64-linux-gnu -Wl,-rpath-link=$PE/usr/lib/x86_64-linux-gnu -L$QT/usr/lib/x86_64-linux-gnu -L$PE/usr/lib/x86_64-linux-gnu -lQt5Widgets -lQt5Gui -lQt5Network -lQt5Core"

# moc 用麒麟 5.12 自带的（与编译头文件版本一致）
MOC="$QT/usr/lib/qt5/bin/moc"
[ -x "$MOC" ] || MOC=$(find "$QT" -name moc -type f | head -1)
$MOC $INCLUDES -o "$B/moc_status.cpp"        "$SRC/fnsync_status_client.h"
$MOC $INCLUDES -o "$B/moc_menu_plugin.cpp"   "$SRC/fnsync_menu_plugin.h"
$MOC $INCLUDES -o "$B/moc_provider.cpp"      "$SRC/fnsync_emblem_provider.h"
$MOC $INCLUDES -o "$B/moc_emblem_plugin.cpp" "$SRC/fnsync_emblem_plugin.h"

$CXX $LDFLAGS -o "$B/libfnsync-peony-menu.so" \
    "$SRC/fnsync_status_client.cpp" \
    "$SRC/fnsync_menu_plugin.cpp" \
    "$B/moc_status.cpp" "$B/moc_menu_plugin.cpp" \
    -lpeony

$CXX $LDFLAGS -o "$B/libfnsync-peony-emblem.so" \
    "$SRC/fnsync_status_client.cpp" \
    "$SRC/fnsync_emblem_provider.cpp" \
    "$SRC/fnsync_emblem_plugin.cpp" \
    "$B/moc_status.cpp" "$B/moc_provider.cpp" "$B/moc_emblem_plugin.cpp" \
    -lpeony

echo "==> 产物"
ls -l "$B"/libfnsync-peony-*.so
echo "==> 依赖"
readelf -d "$B/libfnsync-peony-menu.so" | grep NEEDED
echo "==> glibc/C++ 符号上限（麒麟 V10 为 glibc 2.31 / GLIBCXX 3.4.28）"
for so in "$B"/libfnsync-peony-*.so; do
    echo "  $(basename "$so"): glibc=$(objdump -T "$so" | grep -oP "GLIBC_[0-9.]+" | sort -Vu | tail -1) glibcxx=$(objdump -T "$so" | grep -oP "GLIBCXX_[0-9.]+" | sort -Vu | tail -1)"
done
'
