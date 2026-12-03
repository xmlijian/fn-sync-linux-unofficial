#!/usr/bin/env bash
# 信创版回归验证：按需同步目录在“卸载重装”和“覆盖安装”后不再要求新建空文件夹。
#
# 信创版必须在 Tauri 1 + webkit2gtk-4.0（glibc 2.28）环境里编译，宿主系统不具备该
# 运行库，因此统一在容器里跑。默认复用 fn-t1-base:1 镜像与 xc-x86 的 cargo 缓存；
# 每次执行都是 `docker run --rm`，不留常驻容器。
#
# 用法:
#   ./scripts/verify-reinstall.sh
#   IMAGE=fn-t1-base:1 ./scripts/verify-reinstall.sh
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="${IMAGE:-fn-t1-base:1}"
CACHE="${CACHE:-/home/xmlijian/fn-sync-build/xc-x86}"
PASS=0
FAIL=0
ok()   { printf '  \033[32mPASS\033[0m %s\n' "$1"; PASS=$((PASS+1)); }
bad()  { printf '  \033[31mFAIL\033[0m %s\n' "$1"; FAIL=$((FAIL+1)); }
step() { printf '\n\033[1m== %s ==\033[0m\n' "$1"; }

step "1. 容器内编译 + 单元测试（含重装/升级/污染接管用例）"
if ! command -v docker >/dev/null 2>&1; then
    bad "未找到 docker，无法验证信创版"
elif ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    bad "镜像 $IMAGE 不存在（信创版构建环境未就绪）"
else
    LOG=$(mktemp /tmp/fnsync-reinstall-XXXXXX.log)
    docker run --rm \
        -v "$ROOT:/project" \
        -v "$CACHE/cargo:/opt/cargo" \
        -v "$CACHE/rustup:/opt/rustup" \
        -v "$CACHE/target:/opt/target" \
        -e CARGO_HOME=/opt/cargo -e RUSTUP_HOME=/opt/rustup \
        -e CARGO_TARGET_DIR=/opt/target -e GIT_HASH=verify \
        -e FN_SYNC_APP_DATA_DIR=/tmp/fnsync-verify-data \
        "$IMAGE" bash -lc '
            export PATH=/opt/cargo/bin:$PATH
            mkdir -p "$FN_SYNC_APP_DATA_DIR"
            cd /project/src-tauri
            cargo test --offline --lib -- --test-threads=1' >"$LOG" 2>&1
    if [ $? -eq 0 ]; then
        ok "编译与单元测试通过"
    else
        bad "编译或测试失败，见 $LOG"
        tail -30 "$LOG"
    fi
    for name in \
        reinstall_reopening_same_database_keeps_on_demand_dir_usable \
        upgrade_from_unmarked_polluted_dir_is_adopted \
        validate_adopts_own_nonempty_dir \
        marker_roundtrips_through_xattr \
        set_aside_moves_everything_without_deleting
    do
        grep -q "test .*${name} \.\.\. ok" "$LOG" && ok "$name" || bad "$name 未通过/未执行"
    done
    grep -q "test result: ok" "$LOG" && ok "测试汇总为 ok" || bad "测试汇总非 ok"
fi

step "2. 打包维护脚本语义"
for s in src-tauri/debian/prerm src-tauri/debian/postrm; do
    [ -f "$s" ] || { bad "$s 缺失"; continue; }
    sh -n "$s" && ok "$s 语法正确" || bad "$s 语法错误"
done
grep -q 'fusermount3 -u -z' src-tauri/debian/prerm 2>/dev/null \
    && ok "prerm 会兜底卸载 fuse.fnsync-ondemand" || bad "prerm 缺少卸载兜底"
grep -q 'pkill -TERM' src-tauri/debian/prerm 2>/dev/null \
    && ok "prerm 会优雅停止客户端" || bad "prerm 未停止客户端"
# postrm 绝不能删除用户数据（remove 与 purge 都一样）。
PROBE=$(mktemp -d /tmp/fnsync-postrm-XXXXXX)
SENTINEL="$PROBE/.local/share/fn-sync-client"
mkdir -p "$SENTINEL" && : >"$SENTINEL/keep"
for action in remove purge; do
    HOME="$PROBE" sh src-tauri/debian/postrm "$action" >/dev/null 2>&1
    [ -f "$SENTINEL/keep" ] && ok "postrm $action 不删除用户数据" || bad "postrm $action 删除了用户数据"
done
if grep -qE '^[[:space:]]*rm[[:space:]]' src-tauri/debian/postrm; then
    bad "postrm 含实际执行的删除命令"
else
    ok "postrm 不含实际执行的删除命令"
fi
rm -rf "$PROBE"
grep -q 'maintainer-scripts' src-tauri/Cargo.toml \
    && ok "Cargo.toml 已声明 maintainer-scripts" || bad "Cargo.toml 缺少 maintainer-scripts"

step "结果"
echo "  PASS=$PASS FAIL=$FAIL"
[ "$FAIL" -eq 0 ]
