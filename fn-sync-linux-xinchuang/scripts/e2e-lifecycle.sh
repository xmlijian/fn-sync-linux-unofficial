#!/usr/bin/env bash
# 按需同步全链路 E2E：在真实机器 + 真实 NAS 上验证
#
#   ① 创建按需任务立即挂载（不依赖界面后续调用）
#   ② 删除任务：卸载、保留归属标记
#   ③ 目录留下文件后重建：接管并移到备份，不要求用户清空
#   ④ 覆盖安装（升级）：任务照常恢复挂载
#   ⑤ 卸载：客户端优雅退出、挂载清理、用户数据保留
#   ⑥ 重新安装：启动后自动恢复挂载
#   ⑦ purge：不删除用户数据
#
# 用法（需要密码做 dpkg 操作）：
#   SUDO_PASS=xxx ./scripts/e2e-lifecycle.sh
#   DEB=path/to.deb SUDO_PASS=xxx ./scripts/e2e-lifecycle.sh
#
# 不会删除 ~/.local/share/fn-sync-client；结束时恢复客户端运行与原挂载。
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
ROOT=$(pwd)
PKG=fn-sync-client
DATA="$HOME/.local/share/fn-sync-client"
DB="$DATA/database.sqlite"
DEB=${DEB:-$(ls -t src-tauri/target/debian/${PKG}_*_amd64.deb 2>/dev/null | head -1)}
SUDO="python3 $ROOT/scripts/sudo_run.py"
WORK=$(mktemp -d /tmp/fnsync-e2e-XXXXXX)
chmod 700 "$WORK"
PASS=0
FAIL=0
ok()   { printf '  \033[32mPASS\033[0m %s\n' "$1"; PASS=$((PASS+1)); }
bad()  { printf '  \033[31mFAIL\033[0m %s\n' "$1"; FAIL=$((FAIL+1)); }
info() { printf '  \033[36m··\033[0m %s\n' "$1"; }
step() { printf '\n\033[1m== %s ==\033[0m\n' "$1"; }

[ -n "$DEB" ] && [ -f "$DEB" ] || { echo "找不到 deb 产物，先 cargo deb"; exit 2; }
[ -n "${SUDO_PASS:-}" ] || { echo "需要 SUDO_PASS=密码 来执行安装/卸载"; exit 2; }

# ---------- 工具函数 ----------
# 用内容指纹判断用户数据是否被改动（WAL 模式下文件 md5 会正常变化，不可用）。
fingerprint() {
    python3 - "$DB" <<'PY'
import sqlite3, sys, hashlib
p = sys.argv[1]
try:
    c = sqlite3.connect(f'file:{p}?mode=ro', uri=True)
    tasks = sorted(c.execute("select id,name,mode,open_cloud,status,pc_path,nas_path from tasks").fetchall())
    accs = sorted(c.execute("select id,nas_name,address,username from nas_accounts").fetchall())
    print(hashlib.sha256(repr((tasks, accs)).encode()).hexdigest()[:16])
except Exception:
    print("no-db")
PY
}
tasks_json() {
    python3 - "$DB" <<'PY'
import sqlite3, sys, json
c = sqlite3.connect(f'file:{sys.argv[1]}?mode=ro', uri=True)
rows = c.execute("select id,name,open_cloud,status,pc_path from tasks").fetchall()
print(json.dumps(rows))
PY
}
task_field() { # $1=id $2=column
    python3 - "$DB" "$1" "$2" <<'PY'
import sqlite3, sys
c = sqlite3.connect(f'file:{sys.argv[1]}?mode=ro', uri=True)
r = c.execute(f"select {sys.argv[3]} from tasks where id=?", (sys.argv[2],)).fetchone()
print("" if r is None else r[0])
PY
}
has_mount() { grep -q 'fuse\.fnsync-ondemand' /proc/self/mountinfo; }
is_mounted() { grep -F " $1 " /proc/self/mountinfo 2>/dev/null | grep -q 'fuse\.fnsync-ondemand'; }
mount_count() { grep -c 'fuse\.fnsync-ondemand' /proc/self/mountinfo 2>/dev/null || true; }
client_running() { pgrep -x "$PKG" >/dev/null 2>&1; }
start_client() {
    env -u FN_SYNC_APP_DATA_DIR DISPLAY="${DISPLAY:-:0}" \
        setsid nohup /usr/bin/fn-sync-client >"$WORK/client.log" 2>&1 < /dev/null &
    for _ in $(seq 1 40); do client_running && return 0; sleep 0.25; done
    return 1
}
stop_client() {
    pkill -TERM -x "$PKG" 2>/dev/null || true
    for _ in $(seq 1 60); do client_running || return 0; sleep 0.25; done
    pkill -KILL -x "$PKG" 2>/dev/null || true
    return 0
}
wait_mount() { # $1=path, 最多等 30s
    for _ in $(seq 1 120); do is_mounted "$1" && return 0; sleep 0.25; done
    return 1
}
wait_unmount() {
    for _ in $(seq 1 60); do is_mounted "$1" || return 0; sleep 0.25; done
    return 1
}
# 挂载点真的能读到 NAS 内容才算可用，避免“挂上了但是空的/死的”。
mount_usable() { # $1=path
    local n
    n=$(ls -A "$1" 2>/dev/null | wc -l)
    [ "$n" -gt 0 ]
}
read_probe() { # $1=path，读最小的“非空”文件的前 16 字节
    local f
    f=$(find "$1" -maxdepth 1 -type f -size +0 -printf '%s\t%p\n' 2>/dev/null | sort -n | head -1 | cut -f2-)
    [ -n "$f" ] || return 1
    dd if="$f" bs=16 count=1 status=none 2>/dev/null | wc -c
}

step "0. 基线"
info "包: $(dpkg -l "$PKG" 2>/dev/null | awk '/^ii/{print $3}')  deb: $(basename "$DEB")"
BASELINE=$(fingerprint)
NAMES=$(tasks_json)
info "任务: $NAMES"
info "数据指纹: $BASELINE"
REAL_MP=$(python3 - "$DB" <<'PY'
import sqlite3, sys
c = sqlite3.connect(f'file:{sys.argv[1]}?mode=ro', uri=True)
r = c.execute("select pc_path from tasks where open_cloud=1 order by id limit 1").fetchone()
print(r[0] if r else "")
PY
)
REAL_ID=$(python3 - "$DB" <<'PY'
import sqlite3, sys
c = sqlite3.connect(f'file:{sys.argv[1]}?mode=ro', uri=True)
r = c.execute("select id from tasks where open_cloud=1 order by id limit 1").fetchone()
print(r[0] if r else "")
PY
)
info "按需任务: id=${REAL_ID:-无} 挂载点=${REAL_MP:-无}"
# 没有已存在的按需任务时仍可跑完：第 1 段自检会自己创建，
# 只有“重装后自动恢复已有任务”的检查会跳过。
if [ -n "$REAL_MP" ]; then
    HAVE_OD=1
    REAL_ENTRIES=$(ls -A "$REAL_MP" 2>/dev/null | wc -l)
    info "NAS 可见条目: $REAL_ENTRIES"
else
    HAVE_OD=0
    info "当前没有按需任务：跳过“重装后自动恢复挂载”的检查"
fi

# ------------------------------------------------------------------
step "1. 创建/删除/重建（真实 NAS + 真实 FUSE + 真实数据库函数）"
# 这一段用的是**已安装**的二进制，所以先把被测包装上：否则机器上还是旧版本，
# 旧版本不认识 --selftest-lifecycle 会当成启动参数忽略，直接把 GUI 拉起来。
WANT_VER=$(dpkg-deb -f "$DEB" Version)
INST_VER=$(dpkg -l "$PKG" 2>/dev/null | awk '/^ii/{print $3}')
if [ "$INST_VER" != "$WANT_VER" ]; then
    info "当前安装版本 ${INST_VER:-无} ≠ 被测包 $WANT_VER，先安装被测包"
    $SUDO dpkg -i "$DEB" >"$WORK/dpkg-pre.log" 2>&1 \
      && ok "已安装被测包 $WANT_VER" || { bad "安装被测包失败"; tail -10 "$WORK/dpkg-pre.log"; }
fi
# 本变体（Tauri v1）没有 tauri::test 的 mock runtime，ipc_tests 不参与编译，
# 所以走二进制里的 --selftest-lifecycle：它按 commands::add_task 的顺序调用
# service::tasks::add_task/delete_task + TaskManager::start_task/stop_task，
# 也就是界面点“创建/删除”时执行的同一批函数，且用数据库副本、临时挂载点。
LIFECYCLE_LOG="$WORK/lifecycle.log"
CLIENT_BIN=$(command -v fn-sync-client || echo /usr/bin/fn-sync-client)
timeout 300 "$CLIENT_BIN" --selftest-lifecycle >"$LIFECYCLE_LOG" 2>&1
RC=$?
[ "$RC" -eq 0 ] && ok "生命周期自检退出码 0" || { bad "生命周期自检失败（rc=$RC）"; tail -30 "$LIFECYCLE_LOG"; }
for marker in "① 创建即挂载 OK" "② 删除后已卸载、标记保留 OK" \
              "③ 重建接管遗留文件 OK" "SELFTEST_LIFECYCLE_OK"; do
    grep -q "$marker" "$LIFECYCLE_LOG" && ok "$marker" || bad "缺少步骤：$marker"
done
grep -q "fnsync-leftover-" "$LIFECYCLE_LOG" \
  && ok "遗留文件已移到 .fnsync-leftover-* 备份" || bad "未生成遗留备份"
# 自检本身必须收干净：不留挂载、不留临时目录、不动用户任务。
# 只查自检自己的临时挂载点——机器上可能还有用户自己的按需任务在正常挂载。
grep -q 'fnsync-lifecycle-' /proc/self/mountinfo 2>/dev/null \
  && bad "自检后临时挂载残留" || ok "自检后无临时挂载残留"
[ -z "$(ls -d /tmp/fnsync-lifecycle-* 2>/dev/null)" ] \
  && ok "自检临时目录已清理" || bad "自检临时目录未清理"
[ "$(fingerprint)" = "$BASELINE" ] && ok "自检未改动用户任务" || bad "自检改动了用户数据"

step "2. 覆盖安装（当前版本 → $(dpkg-deb -f "$DEB" Version)）"
BEFORE=$(fingerprint)
$SUDO dpkg -i "$DEB" >"$WORK/dpkg-overwrite.log" 2>&1 \
  && ok "覆盖安装命令成功" || { bad "覆盖安装失败"; tail -10 "$WORK/dpkg-overwrite.log"; }
dpkg -l "$PKG" 2>/dev/null | grep -q "$(dpkg-deb -f "$DEB" Version)" \
  && ok "版本已更新为 $(dpkg-deb -f "$DEB" Version)" || bad "版本未更新"
[ "$(fingerprint)" = "$BEFORE" ] && ok "覆盖安装后用户数据未变" || bad "覆盖安装后数据被改动"
client_running && bad "覆盖安装后仍残留旧进程" || ok "旧进程已被 prerm 停止"
has_mount && bad "覆盖安装后仍有挂载残留" || ok "挂载已随进程退出清理"
start_client && ok "客户端已启动" || bad "客户端启动失败"
if [ "$HAVE_OD" = 1 ]; then
    wait_mount "$REAL_MP" && ok "任务自动恢复挂载" || bad "重装后未恢复挂载（$REAL_MP）"
    mount_usable "$REAL_MP" && ok "挂载可读，NAS 条目可见" || bad "挂载点为空或不可读"
    [ "$(task_field "$REAL_ID" open_cloud)" = "1" ] && ok "任务仍标记为按需同步" || bad "open_cloud 被改动"
else
    info "无按需任务：跳过自动恢复挂载检查"
fi
[ "$(fingerprint)" = "$BEFORE" ] && ok "覆盖安装并启动后数据未变" || bad "数据被改动"

step "3. 卸载（dpkg -r）"
BEFORE=$(fingerprint)
$SUDO dpkg -r "$PKG" >"$WORK/dpkg-remove.log" 2>&1 \
  && ok "卸载命令成功" || { bad "卸载失败"; tail -10 "$WORK/dpkg-remove.log"; }
dpkg -l "$PKG" 2>/dev/null | grep -q '^ii' && bad "包仍处于已安装状态" || ok "包已移除"
client_running && bad "卸载后进程残留" || ok "客户端已优雅退出"
if [ "$HAVE_OD" = 1 ]; then
    wait_unmount "$REAL_MP" && ok "按需挂载已卸载" || bad "卸载后挂载残留"
else
    info "无按需任务：跳过挂载卸载检查"
fi
has_mount && bad "仍有 fuse.fnsync-ondemand 挂载" || ok "无任何按需挂载残留"
[ -d "$DATA" ] && ok "用户数据目录保留" || bad "用户数据目录被删除"
[ "$(fingerprint)" = "$BEFORE" ] && ok "卸载后任务与账号未变" || bad "卸载后数据被改动"
[ -n "$(ls -A "$DATA/ondemand" 2>/dev/null)" ] && ok "按需缓存保留（重挂更快）" || info "无按需缓存（首次使用可忽略）"

step "4. 重新安装并验证自动恢复"
$SUDO dpkg -i "$DEB" >"$WORK/dpkg-reinstall.log" 2>&1 \
  && ok "重装命令成功" || { bad "重装失败"; tail -10 "$WORK/dpkg-reinstall.log"; }
dpkg -l "$PKG" 2>/dev/null | grep -q '^ii' && ok "包状态正常" || bad "包状态异常"
start_client && ok "客户端已启动" || bad "客户端启动失败"
if [ "$HAVE_OD" = 1 ]; then
    wait_mount "$REAL_MP" && ok "启动后自动恢复挂载" || bad "重装后未自动挂载（$REAL_MP）"
    mount_usable "$REAL_MP" && ok "挂载可读，NAS 条目可见" || bad "挂载点为空或不可读"
    BYTES=$(read_probe "$REAL_MP")
    if [ -z "$BYTES" ]; then
        info "任务目录里没有可直接读的非空文件，跳过内容读取检查"
    elif [ "$BYTES" -gt 0 ]; then
        ok "挂载可实际读取文件内容（$BYTES 字节）"
    else
        bad "读取挂载文件失败"
    fi
else
    info "无按需任务：跳过挂载读取检查"
fi
[ "$(fingerprint)" = "$BASELINE" ] && ok "重装后数据与最初基线一致" || bad "数据与基线不一致"

step "5. purge 不删除用户数据"
BEFORE=$(fingerprint)
$SUDO dpkg -P "$PKG" >"$WORK/dpkg-purge.log" 2>&1 \
  && ok "purge 命令成功" || { bad "purge 失败"; tail -10 "$WORK/dpkg-purge.log"; }
[ -d "$DATA" ] && ok "purge 后用户数据目录仍在" || bad "purge 删除了用户数据目录"
[ -f "$DB" ] && ok "purge 后任务数据库仍在" || bad "purge 删除了数据库"
[ "$(fingerprint)" = "$BEFORE" ] && ok "purge 后任务与账号完整" || bad "purge 后数据被改动"
has_mount && bad "purge 后挂载残留" || ok "purge 后无挂载残留"

step "6. 最终安装并恢复运行"
$SUDO dpkg -i "$DEB" >"$WORK/dpkg-final.log" 2>&1 \
  && ok "安装成功" || { bad "安装失败"; tail -10 "$WORK/dpkg-final.log"; }
start_client && ok "客户端已启动" || bad "客户端启动失败"
if [ "$HAVE_OD" = 1 ]; then
    wait_mount "$REAL_MP" && ok "按需挂载已恢复" || bad "未恢复挂载"
else
    info "无按需任务：跳过挂载恢复检查"
fi
[ "$(fingerprint)" = "$BASELINE" ] && ok "最终数据与基线一致" || bad "最终数据异常"
info "当前任务: $(tasks_json)"
info "当前挂载数: $(mount_count)"

rm -rf "$WORK"
step "结果"
echo "  PASS=$PASS FAIL=$FAIL"
[ "$FAIL" -eq 0 ]
