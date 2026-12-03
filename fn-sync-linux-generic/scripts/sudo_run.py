#!/usr/bin/env python3
"""用 pty 模拟终端执行 sudo（系统禁用了非 TTY 的 sudo 密码管道）。

认证失败要立刻返回，而不是一直读 pty 直到超时——否则调用方会误以为命令卡住。
"""
import os
import pty
import select
import sys
import time

PASSWORD = os.environ.get("SUDO_PASS")
if not PASSWORD:
    raise SystemExit("SUDO_PASS is required")

AUTH_FAILED_MARKERS = (
    b"Authentication failed",
    "认证失败".encode(),
    b"incorrect password",
)


def _drain(fd: bytes | int) -> bytes:
    """读取 pty 上已经就绪的剩余输出。"""
    out = b""
    for _ in range(20):
        ready, _, _ = select.select([fd], [], [], 0.05)
        if fd not in ready:
            break
        try:
            chunk = os.read(fd, 4096)
        except OSError:
            break
        if not chunk:
            break
        out += chunk
    return out


def run_sudo(cmd: list[str], timeout: float = 180.0) -> int:
    pid, fd = pty.fork()
    if pid == 0:
        os.execvp("sudo", ["sudo", "-S", "-k", "-p", ""] + cmd)

    time.sleep(0.4)
    try:
        os.write(fd, (PASSWORD + "\n").encode())
    except OSError:
        pass

    out = b""
    auth_failed = False
    status = None
    deadline = time.time() + timeout
    while time.time() < deadline:
        ready, _, _ = select.select([fd], [], [], 0.2)
        if fd in ready:
            try:
                chunk = os.read(fd, 4096)
            except OSError:
                chunk = b""
            if chunk:
                out += chunk
                if any(marker in out for marker in AUTH_FAILED_MARKERS):
                    auth_failed = True
                    break
        done, st = os.waitpid(pid, os.WNOHANG)
        if done == pid:
            status = st
            out += _drain(fd)
            break

    try:
        os.close(fd)
    except OSError:
        pass
    if status is None:
        try:
            os.kill(pid, 9)
        except OSError:
            pass
        os.waitpid(pid, 0)

    text = out.decode("utf-8", "replace")
    for line in text.splitlines():
        if line.strip() and not any(
            marker.decode() in line for marker in AUTH_FAILED_MARKERS
        ):
            print(line)

    if auth_failed:
        raise SystemExit("sudo authentication failed: SUDO_PASS is incorrect")
    if status is None:
        raise SystemExit("sudo timed out")
    return os.waitstatus_to_exitcode(status)


if __name__ == "__main__":
    sys.exit(run_sudo(sys.argv[1:]))
