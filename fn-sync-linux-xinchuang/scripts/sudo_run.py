#!/usr/bin/env python3
"""用 pty 模拟终端执行 sudo（系统禁用了非 TTY 的 sudo 密码管道）。"""
import os
import pty
import sys
import time

PASSWORD = os.environ.get("SUDO_PASS")
if not PASSWORD:
    raise SystemExit("SUDO_PASS is required")


# 注意：目标机（麒麟 V10 SP1 / UOS 20）自带 python3 是 3.7，不能用
# `list[str]` 这类 3.9 才支持的注解，否则脚本在真机上直接 TypeError。
def run_sudo(cmd, timeout=180.0):
    pid, fd = pty.fork()
    if pid == 0:
        os.execvp("sudo", ["sudo", "-S", "-k", "-p", ""] + cmd)

    time.sleep(0.4)
    try:
        os.write(fd, (PASSWORD + "\n").encode())
    except OSError:
        pass

    out = b""
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            chunk = os.read(fd, 4096)
        except OSError:
            break
        if not chunk:
            break
        out += chunk
    try:
        os.close(fd)
    except OSError:
        pass
    _, status = os.waitpid(pid, 0)
    text = out.decode("utf-8", "replace")
    # 过滤掉密码提示噪音
    for line in text.splitlines():
        if line.strip() and "Authentication failed" not in line:
            print(line)
    # os.waitstatus_to_exitcode 也是 3.9 才有的，目标机 3.7 上手工换算。
    if os.WIFEXITED(status):
        return os.WEXITSTATUS(status)
    if os.WIFSIGNALED(status):
        return 128 + os.WTERMSIG(status)
    return 1


if __name__ == "__main__":
    sys.exit(run_sudo(sys.argv[1:]))
