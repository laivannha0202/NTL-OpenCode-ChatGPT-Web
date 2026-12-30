#!/usr/bin/env python3
"""ntl setup và ntl browser với trình duyệt Chromium thật, không hiện cửa sổ, trên trang đăng nhập giả ở 127.0.0.1.

Cần bản debug của ntl: chỉ bản đó nhận địa chỉ thử. Dùng: scripts/browser_test.py [target/debug/ntl]
"""
import http.server, json, os, pathlib, shutil, subprocess, sys, tempfile, threading, time
from terminal import ok

HERE = pathlib.Path(__file__).resolve().parent.parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "target/debug/ntl").resolve())
BROWSER = os.environ.get("NTL_TEST_BROWSER") or next(
    filter(None, map(shutil.which, ("google-chrome-stable", "chromium", "brave-browser-stable", "microsoft-edge-stable"))), None)
if not BROWSER:
    print("SKIPPED chưa có trình duyệt họ Chromium")
    raise SystemExit(0)
if os.environ.get("NTL_INNER") != "1":
    os.environ["NTL_INNER"] = "1"
    os.execvp("bwrap", ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/",
                        "--proc", "/proc", "--", sys.executable, __file__, NTL])

WORK = pathlib.Path(tempfile.mkdtemp(prefix="ntl-br-"))
seen, expire = [], [False]


class Site(http.server.BaseHTTPRequestHandler):
    """Lần đầu cấp cookie như một lần đăng nhập. Các lần sau chỉ ghi lại trình duyệt có gửi nó không."""

    def do_GET(self):
        if self.path != "/":
            self.send_error(404)
            return
        seen.append("signed_in" if "phien=1" in (self.headers.get("Cookie") or "") and not expire[0] else "signed_out")
        self.send_response(200)
        self.send_header("Set-Cookie", "phien=1; Max-Age=86400; HttpOnly")
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"ok")

    def log_message(self, *_):
        pass


site = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
threading.Thread(target=site.serve_forever, daemon=True).start()
wrapper = WORK / "headless"
wrapper.write_text(f'#!/bin/sh\nexec "{BROWSER}" --headless=new --disable-gpu --disable-background-networking "$@"\n')
wrapper.chmod(0o755)
ENV = {"PATH": "/usr/bin:/bin", "HOME": str(WORK / "home"), "DISPLAY": ":99", "NTL_BROWSER_URL": f"http://127.0.0.1:{site.server_port}/"}


def start(*args):
    return subprocess.Popen([NTL, "--json", *args], env=ENV, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)


def ntl(*args):
    return json.loads(start(*args).communicate(timeout=60)[0])


def visits(count, seconds=20):
    end = time.time() + seconds
    while len(seen) < count and time.time() < end:
        time.sleep(0.05)
    return len(seen) >= count


try:
    (WORK / "home").mkdir()
    # Hai lần setup cùng lúc trên một profile.
    both = [start("setup", "--browser", str(wrapper)) for _ in range(2)]
    answers = [json.loads(p.communicate(timeout=60)[0]) for p in both]
    opened = [a for a in answers if a.get("started")]
    ok(len(opened) == 1 and all(a.get("error", "BUSY") == "BUSY" for a in answers), "hai setup cùng lúc: chỉ một trình duyệt được mở", answers)
    ok(visits(1) and seen[0] == "signed_out", "trang mở lần đầu, chưa đăng nhập", seen)
    time.sleep(2)  # trình duyệt ghi cookie xuống đĩa
    ok(ntl("browser", "close")["closed"] is True, "browser close đóng đúng cửa sổ của ntl")
    count = len(seen)
    ok(ntl("browser", "open")["started"] is True and visits(count + 1) and seen[-1] == "signed_in", "mở lại: đăng nhập còn trong profile riêng", seen)
    # Chế độ headless không mở trang mà tiến trình thứ hai chuyển sang; cửa sổ thật thì có. Ở đây chỉ xét tiến trình.
    pid = ntl("browser", "status")["pid"]
    again = ntl("browser", "open")
    ok(again["started"] is False and again["pid"] == pid, "đang mở: không tạo trình duyệt thứ hai", again)
    os.kill(pid, 9)
    time.sleep(1)
    ok(ntl("browser", "status")["running"] is False, "trình duyệt chết đột ngột: không báo là đang chạy")
    count = len(seen)
    ok(ntl("browser", "open")["started"] is True and visits(count + 1) and seen[-1] == "signed_in", "mở lại được sau khi chết đột ngột", seen)

    expire[0] = True
    ntl("browser", "close")
    count = len(seen)
    ntl("browser", "open")
    visits(count + 1)
    ok(seen[-1] == "signed_out" and ntl("browser", "status")["login"] == "UNKNOWN", "hết phiên: ntl không tự đoán trạng thái đăng nhập")
    ok(ntl("setup", "--account", "signed-out")["login"] == "LOGIN_REQUIRED", "người dùng báo hết phiên: LOGIN_REQUIRED")
    expire[0] = False

    ntl("browser", "close")
    ok(ntl("browser", "forget", "--yes")["removed"] is True, "browser forget xóa profile")
    count = len(seen)
    ntl("browser", "open")
    ok(visits(count + 1) and seen[-1] == "signed_out", "sau forget không còn đăng nhập", seen)
finally:
    ntl("browser", "close")
    shutil.rmtree(WORK, ignore_errors=True)
