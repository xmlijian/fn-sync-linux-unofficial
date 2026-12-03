#!/usr/bin/env bash
# 端到端验证：按需同步目录在“卸载重装”和“覆盖安装”后都不再要求新建空文件夹。
#
# 不安装到系统、不影响正在运行的客户端：
#   - 用隔离的 FN_SYNC_APP_DATA_DIR（独立任务库/归属标记/缓存）；
#   - 直接驱动真实二进制里的仓库层测试（FN_SYNC_FUSE_TEST=1 时含真实 FUSE 挂载）。
#
# 用法：
#   SUDO_PASS=xxx ./scripts/verify-reinstall.sh          # 额外做真实 dpkg 验证（需要密码）
#   ./scripts/verify-reinstall.sh                        # 只做隔离环境验证
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
ROOT=$(pwd)
export GIT_HASH=${GIT_HASH:-$(git rev-parse --short HEAD 2>/dev/null || echo dev)}
PASS=0
FAIL=0
ok()   { printf '  \033[32mPASS\033[0m %s\n' "$1"; PASS=$((PASS+1)); }
bad()  { printf '  \033[31mFAIL\033[0m %s\n' "$1"; FAIL=$((FAIL+1)); }
step() { printf '\n\033[1m== %s ==\033[0m\n' "$1"; }

step "1. 隔离数据目录 + 真实 FUSE 回归测试"
WORK=$(mktemp -d /tmp/fnsync-verify-XXXXXX)
export FN_SYNC_APP_DATA_DIR="$WORK/data"
mkdir -p "$FN_SYNC_APP_DATA_DIR"
export FN_SYNC_FUSE_TEST=1
LOG="$WORK/test.log"
: >"$LOG"
# 只跑本次相关的用例；仓库里另有 #[ignore] 的“需要真实 NAS”集成测试
# （缺 FN_SYNC_* 环境变量会 panic），不属于本次回归范围，故不执行。
(cd src-tauri && cargo test --lib -- --test-threads=1 >>"$LOG" 2>&1) \
  && ok "单元测试通过" || { bad "单元测试失败，见 $LOG"; tail -30 "$LOG"; }
(cd src-tauri && cargo test --lib tasks::ondemand::mount_tests -- --ignored --test-threads=1 >>"$LOG" 2>&1) \
  && ok "真实 FUSE 挂载测试通过" || { bad "FUSE 测试失败，见 $LOG"; tail -30 "$LOG"; }
for name in \
  reinstall_reopening_same_database_keeps_on_demand_dir_usable \
  upgrade_from_unmarked_polluted_dir_is_adopted \
  reopen_after_uninstall_mounts_again \
  polluted_mountpoint_with_marker_is_moved_aside \
  nonempty_dir_without_marker_is_rejected \
  mountpoint_owned_by_other_task_is_rejected
do
  if grep -q "test .*${name} \.\.\. ok" "$LOG"; then
    ok "$name"
  else
    bad "$name 未通过/未执行"
  fi
done
grep -q "test result: ok" "$LOG" || bad "测试汇总非 ok"

step "2. 验证 prerm 脚本语法与 umount 解析（不执行 pkill，不影响运行实例）"
for s in src-tauri/debian/prerm src-tauri/debian/postrm; do
  [ -f "$s" ] || { bad "$s 缺失"; continue; }
  sh -n "$s" && ok "$s 语法正确" || bad "$s 语法错误"
done
grep -q 'fusermount3 -u -z' src-tauri/debian/prerm \
  && ok "prerm 会兜底卸载 fuse.fnsync-ondemand" || bad "prerm 缺少卸载兜底"
# 安全约定：postrm 绝不能删除用户数据（remove 和 purge 都一样）。
# 这里只在沙盒 HOME 下执行，且断言数据仍然存在；不枚举真实家目录。
SENTINEL="$WORK/postrm-probe/.local/share/fn-sync-client"
mkdir -p "$SENTINEL" && : >"$SENTINEL/keep"
for action in remove purge; do
    HOME="$WORK/postrm-probe" sh src-tauri/debian/postrm "$action" >/dev/null 2>&1
    if [ -f "$SENTINEL/keep" ]; then
        ok "postrm $action 不删除用户数据"
    else
        bad "postrm $action 删除了用户数据"
    fi
done
# 只检测“真正执行的 rm 命令”（行首为 rm），提示语里出现的 rm -rf 不算。
if grep -qE '^[[:space:]]*rm[[:space:]]' src-tauri/debian/postrm; then
    bad "postrm 含实际执行的删除命令"
else
    ok "postrm 不含实际执行的删除命令"
fi
# prerm 只做语法检查，不在脚本里真实执行：它会 pkill 正在运行的客户端。
sh -n src-tauri/debian/prerm && ok "prerm 可执行（语法）" || bad "prerm 语法错误"

step "3. 验证打出的 deb 已内置维护脚本"
DEB=$(ls -t src-tauri/target/debian/fn-sync-client_*_amd64.deb 2>/dev/null | head -1)
if [ -n "$DEB" ]; then
  CTL=$(mktemp -d)
  dpkg-deb -e "$DEB" "$CTL" 2>/dev/null
  [ -f "$CTL/prerm" ]  && ok "$(basename "$DEB") 含 prerm"  || bad "deb 缺 prerm"
  [ -f "$CTL/postrm" ] && ok "$(basename "$DEB") 含 postrm" || bad "deb 缺 postrm"
  grep -q 'purge' "$CTL/postrm" 2>/dev/null && ok "postrm 内容正确" || bad "postrm 内容异常"
  rm -rf "$CTL"
else
  bad "未找到 deb 产物（先运行 cargo deb）"
fi

# 用“内容指纹”而不是文件 md5：WAL 模式下主库文件会随 checkpoint 正常变化，
# md5 比较会产生假失败。指纹只反映任务/账号的真实内容。
fingerprint() {
    python3 - <<'PY'
import sqlite3, os, hashlib
p = os.path.expanduser('~/.local/share/fn-sync-client/database.sqlite')
try:
    c = sqlite3.connect(f'file:{p}?mode=ro', uri=True)
    tasks = sorted(c.execute("select id,name,mode,open_cloud,status,pc_path,nas_path from tasks").fetchall())
    accs = sorted(c.execute("select id,nas_name,address,username from nas_accounts").fetchall())
    print(hashlib.sha256(repr((tasks, accs)).encode()).hexdigest()[:16])
except Exception:
    print("no-db")
PY
}

if [ -n "${SUDO_PASS:-}" ] && [ -n "$DEB" ]; then
  step "4. 真实 dpkg 覆盖安装/卸载重装（需要密码）"
  SUDO="python3 $ROOT/scripts/sudo_run.py"
  WAS_RUNNING=0; pgrep -x fn-sync-client >/dev/null 2>&1 && WAS_RUNNING=1
  BEFORE=$(fingerprint)
  echo "  基线指纹: $BEFORE"

  $SUDO dpkg -i "$DEB" >/dev/null 2>&1 && ok "覆盖安装成功" || bad "覆盖安装失败"
  dpkg -l fn-sync-client 2>/dev/null | grep -q "$(dpkg-deb -f "$DEB" Version)" \
    && ok "版本已更新" || bad "版本未更新"
  [ "$(fingerprint)" = "$BEFORE" ] && ok "覆盖安装后数据未变" || bad "覆盖安装后数据被改动"

  $SUDO dpkg -r fn-sync-client >/dev/null 2>&1 && ok "卸载成功" || bad "卸载失败"
  [ -d "$HOME/.local/share/fn-sync-client" ] && ok "卸载后保留用户数据" || bad "卸载误删用户数据"
  [ "$(fingerprint)" = "$BEFORE" ] && ok "卸载后数据未变" || bad "卸载后数据被改动"
  pgrep -x fn-sync-client >/dev/null 2>&1 && bad "卸载后仍有进程残留" || ok "卸载后进程已退出"
  grep -qi fnsync-ondemand /proc/self/mountinfo && bad "卸载后仍有按需挂载残留" || ok "卸载后无挂载残留"

  $SUDO dpkg -i "$DEB" >/dev/null 2>&1 && ok "重装成功" || bad "重装失败"
  dpkg -l fn-sync-client 2>/dev/null | grep -q '^ii' && ok "重装后包状态正常" || bad "重装后包状态异常"
  [ "$(fingerprint)" = "$BEFORE" ] && ok "重装后数据未变" || bad "重装后数据被改动"

  if [ "$WAS_RUNNING" = "1" ]; then
      # 必须清掉 FN_SYNC_APP_DATA_DIR，否则重启的客户端会用测试数据目录。
      env -u FN_SYNC_APP_DATA_DIR DISPLAY="${DISPLAY:-:0}" \
          setsid nohup /usr/bin/fn-sync-client >/dev/null 2>&1 < /dev/null &
      for _ in $(seq 1 20); do pgrep -x fn-sync-client >/dev/null && break; sleep 0.3; done
      pgrep -x fn-sync-client >/dev/null && ok "已恢复客户端运行" || bad "客户端未能恢复运行"
  fi
else
  step "4. 真实 dpkg 验证（已跳过：未提供 SUDO_PASS）"
  echo "  → 提供 SUDO_PASS=密码 重跑本脚本即可执行真实安装/卸载/重装"
fi

step "结果"
echo "  PASS=$PASS FAIL=$FAIL   临时目录: $WORK"
[ "$FAIL" -eq 0 ]
