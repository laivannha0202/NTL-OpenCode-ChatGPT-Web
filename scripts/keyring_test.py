#!/usr/bin/env python3
"""Khóa tunnel trong keyring thật của desktop, bằng một khóa giả và một HOME tạm. Cất, đọc, rồi xóa sạch chính mục đó.

Dùng: scripts/keyring_test.py [ntl]. Cần secret-tool và keyring đã mở khóa. Không đọc hay liệt kê mục nào khác.
"""
import json, os, pathlib, pty, secrets, select, shutil, subprocess, sys, tempfile, time

NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/ntl").resolve())
CLIENT = os.environ.get("TUNNEL_CLIENT")
if not shutil.which("secret-tool") or not CLIENT or not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
    print("SKIPPED cần secret-tool, phiên desktop và TUNNEL_CLIENT")
    raise SystemExit(0)
WORK = pathlib.Path(tempfile.mkdtemp(prefix="ntl-keyring-"))
KEY, TUNNEL = "sk-fake-" + secrets.token_hex(16), "tunnel_" + secrets.token_hex(16)
ENV = {"PATH": f"{pathlib.Path(CLIENT).resolve().parent}:/usr/bin:/bin", "HOME": str(WORK), "LANG": "C.UTF-8", "DBUS_SESSION_BUS_ADDRESS": os.environ["DBUS_SESSION_BUS_ADDRESS"]}


def ok(good, name, why=""):
    print(("PASS " if good else "FAIL ") + name + ("" if good else f": {why}"))
    if not good:
        raise SystemExit(1)


def held():
    return [p for p in WORK.rglob("*") if p.is_file() and KEY.encode() in p.read_bytes()]


def kept():
    find = ["secret-tool", "lookup", "service", "ntl", "profile", "default", "tunnel", TUNNEL]
    return subprocess.run(find, env=ENV, capture_output=True, text=True).stdout.strip()


def ntl(*args):
    return json.loads(subprocess.run([NTL, "--json", *args], env=ENV, cwd=WORK, capture_output=True, text=True).stdout)


def setup():
    """Khóa chỉ đi qua bàn phím của một terminal, như người dùng dán."""
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(WORK)
        os.execve(NTL, [NTL, "--json", "tunnel", "setup", TUNNEL, "--client", str(pathlib.Path(CLIENT).resolve()), "--store", "keyring"], ENV)
    shown, sent, end = b"", False, time.time() + 60
    while time.time() < end:
        if select.select([fd], [], [], 0.3)[0]:
            try:
                shown += os.read(fd, 65536)
            except OSError:
                break
        elif not sent and shown:
            os.write(fd, KEY.encode() + b"\n")
            sent = True
    return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]), shown


try:
    code, shown = setup()
    ok(code == 0 and KEY.encode() not in shown, "cất khóa giả vào keyring thật, khóa không hiện", shown.decode(errors="replace")[-400:])
    ok(ntl("tunnel", "status")["key_store"] == "keyring" and not held(), "không tệp nào trong HOME giữ khóa", held())
    ok(kept() == KEY, "khóa đọc lại được từ keyring đúng mục của hồ sơ này")
    ntl("tunnel", "forget")
    ok(ntl("tunnel", "status")["configured"] is False and kept() == "", "forget xóa cấu hình và mục trong keyring")
finally:
    subprocess.run([NTL, "tunnel", "forget"], env=ENV, cwd=WORK, capture_output=True)
    shutil.rmtree(WORK, ignore_errors=True)
