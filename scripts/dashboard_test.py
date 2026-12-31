#!/usr/bin/env python3
"""Trang quản trị trong một trình duyệt họ Chromium thật, không giao diện, không mạng ngoài, HOME tạm.
Đăng nhập bằng liên kết một lần, mở từng trang ở 390 và 1366 px, sáng và tối, đi bằng phím Tab, hủy một task sau khi mở khóa,
rồi tắt máy chủ và chờ trang báo mất kết nối.

Dùng: scripts/dashboard_test.py [ntl]     NTL_TEST_BROWSER=/đường/dẫn để chọn trình duyệt
NTL_SHOTS=THƯ_MỤC giữ lại ảnh chụp từng trang.
"""
import base64, json, os, pathlib, shutil, socket, struct, subprocess, sys, tempfile, time, urllib.request
from terminal import ok

HERE = pathlib.Path(__file__).resolve().parent.parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "target/release/ntl").resolve())
BROWSER = os.environ.get("NTL_TEST_BROWSER") or next(
    filter(None, map(shutil.which, ("google-chrome-stable", "chromium", "brave-browser-stable", "brave-browser", "microsoft-edge-stable"))), None)
if not BROWSER:
    print("SKIPPED chưa có trình duyệt họ Chromium")
    raise SystemExit(0)
if os.environ.get("NTL_INNER") != "1":
    os.environ["NTL_INNER"] = "1"
    os.execvp("bwrap", ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/",
                        "--proc", "/proc", "--", sys.executable, __file__, NTL])

WORK = pathlib.Path(tempfile.mkdtemp(prefix="ntl-dash-"))
HOME, REPO, OTHER = WORK / "home", WORK / "repo", WORK / "du-an-thu-hai"
ENV = {"PATH": "/usr/bin:/bin", "HOME": str(HOME), "LANG": "C.UTF-8"}
SHOTS = os.environ.get("NTL_SHOTS")
FIX = "@@ -4,3 +4,3 @@\n def add(a, b):\n     \"\"\"Trả về a + b.\"\"\"\n-    return a + abs(b)\n+    return a + b\n"
PAGES = ["overview", "profiles", "browser", "keys", "tunnel", "mcp", "models", "projects", "sessions", "skills", "harness", "log", "updates"]


def ntl(*args, cwd=REPO):
    out = subprocess.run([NTL, "--json", *args], cwd=cwd, env=ENV, capture_output=True, text=True)
    return json.loads(out.stdout)


class Page:
    """Một tab, điều khiển qua DevTools bằng WebSocket viết tay."""

    def __init__(self, url):
        host, _, path = url.removeprefix("ws://").partition("/")
        name, port = host.split(":")
        self.sock = socket.create_connection((name, int(port)), timeout=30)
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall(f"GET /{path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                          f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        self.data = b""
        while b"\r\n\r\n" not in self.data:
            self.data += self.sock.recv(4096)
        head, self.data = self.data.split(b"\r\n\r\n", 1)
        assert b" 101 " in head, head
        self.count, self.errors = 0, []

    def take(self, n):
        while len(self.data) < n:
            more = self.sock.recv(1 << 16)
            assert more, "trình duyệt đã đóng"
            self.data += more
        part, self.data = self.data[:n], self.data[n:]
        return part

    def receive(self):
        whole = b""
        while True:
            first, second = self.take(2)
            size = second & 127
            if size >= 126:
                size = int.from_bytes(self.take(2 if size == 126 else 8), "big")
            whole += self.take(size)
            if first & 0x80:
                return json.loads(whole)

    def send(self, method, **params):
        self.count += 1
        body = json.dumps({"id": self.count, "method": method, "params": params}).encode()
        size = len(body)
        head = bytes([0x81]) + (bytes([0x80 | size]) if size < 126 else bytes([0xFE]) + struct.pack(">H", size))
        mask = os.urandom(4)
        self.sock.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(body)))
        while True:
            message = self.receive()
            if message.get("id") == self.count:
                assert "error" not in message, message
                return message["result"]
            event, data = message.get("method"), message.get("params", {})
            if event == "Runtime.exceptionThrown":
                self.errors.append(data["exceptionDetails"].get("text", "") + str(data["exceptionDetails"].get("exception", {}).get("description")))
            elif event == "Runtime.consoleAPICalled" and data["type"] in ("error", "assert", "warning"):
                self.errors.append(str([a.get("value", a.get("description")) for a in data["args"]]))
            elif event == "Log.entryAdded" and data["entry"]["level"] == "error":
                self.errors.append(data["entry"]["text"])

    def js(self, code):
        result = self.send("Runtime.evaluate", expression=code, returnByValue=True, awaitPromise=True)
        assert "exceptionDetails" not in result, result
        return result["result"].get("value")

    def wait(self, code, name, seconds=30):
        end = time.time() + seconds
        while not (found := self.js(code)):
            if time.time() > end:
                ok(False, name, self.js("document.body.innerText")[:2000])
            time.sleep(0.05)
        ok(True, name)
        return found

    def view(self, width, scheme):
        self.width = width
        self.send("Emulation.setDeviceMetricsOverride", width=width, height=768 if width > 800 else 844, deviceScaleFactor=1, mobile=False)
        self.send("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": scheme}])

    def go(self, hash):
        self.js(f"location.hash = '#/{hash}'")
        # The heading is replaced only when the answer of this page has arrived.
        loaded = "new Promise((r) => setTimeout(() => r(!document.getElementById('page').hasAttribute('aria-busy')), 60))"
        end = time.time() + 30
        while not self.js(loaded):
            ok(time.time() < end, f"trang {hash} tải xong", self.js("document.body.innerText")[:2000])

    def shot(self, name):
        if SHOTS:
            size = self.send("Page.getLayoutMetrics")["cssContentSize"]
            image = self.send("Page.captureScreenshot", captureBeyondViewport=True,
                              clip={"x": 0, "y": 0, "width": self.width, "height": min(size["height"], 2400), "scale": 1})
            pathlib.Path(SHOTS, f"{name}.png").write_bytes(base64.b64decode(image["data"]))

    def tab(self):
        for kind in ("keyDown", "keyUp"):
            self.send("Input.dispatchKeyEvent", type=kind, key="Tab", code="Tab", windowsVirtualKeyCode=9)
        return self.js("(() => { const a = document.activeElement; return a.id || a.textContent.trim() })()")

    def press(self, key, code, number, text=""):
        for kind in ("keyDown", "keyUp"):
            self.send("Input.dispatchKeyEvent", type=kind, key=key, code=code, windowsVirtualKeyCode=number, text=text if kind == "keyDown" else "")


def setup():
    HOME.mkdir()
    for repo in (REPO, OTHER):
        subprocess.run([HERE / "scripts/fixture.sh", repo], check=True)
        ntl("init", "--test", "unit=python3 -m unittest discover -s tests -v", cwd=repo)
    done = ntl("pack", "--yes", "sửa calc.py để test xanh")
    reply = {"schema_version": 1, "task_id": done["task_id"], "base_sha": done["base_sha"], "generation": done["generation"],
             "changes": [{"path": "calc.py", "diff": FIX, "old_sha256": __import__("hashlib").sha256((REPO / "calc.py").read_bytes()).hexdigest()}],
             "tests": ["unit"], "summary": "sửa phép cộng"}
    (WORK / "reply.json").write_text(json.dumps(reply))
    applied = ntl("apply", str(WORK / "reply.json"))
    ok(applied.get("status") == "DONE", "dữ liệu mẫu: một task đã xong", applied)
    waiting = ntl("pack", "--yes", "thêm hàm trừ vào calc.py", cwd=OTHER)
    ok(waiting.get("status") == "WAITING_USER", "dữ liệu mẫu: một task đang chờ", waiting)
    return done["task_id"], waiting["task_id"]


def main():
    done, waiting = setup()
    started = ntl("dashboard", "start", "--no-open")
    ok(started.get("running"), "trang quản trị chạy ở nền", started)
    link = ntl("dashboard", "open", "--no-open")["link"]
    browser = subprocess.Popen([BROWSER, "--headless=new", f"--user-data-dir={WORK}/browser", "--remote-debugging-port=0", "--no-first-run",
                                "--disable-gpu", "--disable-background-networking", "--no-default-browser-check", "about:blank"],
                               env={**ENV, "HOME": str(WORK)}, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        active = WORK / "browser/DevToolsActivePort"
        end = time.time() + 30
        while not (active.exists() and active.read_text().count("\n")) and time.time() < end and browser.poll() is None:
            time.sleep(0.05)
        ok(active.exists(), "trình duyệt mở cổng điều khiển", BROWSER)
        port = active.read_text().split()[0]
        targets = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=10))
        page = Page(next(t for t in targets if t["type"] == "page")["webSocketDebuggerUrl"])
        for domain in ("Runtime", "Log", "Page"):
            page.send(f"{domain}.enable")
        page.view(1366, "light")
        page.send("Page.navigate", url=link)
        page.wait("!document.getElementById('top')?.hidden && !!document.querySelector('.tiles')", "đăng nhập bằng liên kết một lần")
        ok(page.js("location.pathname + location.hash") == "/", "mã đăng nhập không còn trên thanh địa chỉ", page.js("location.href"))
        ok(page.js("document.cookie") == "", "cookie phiên không đọc được từ script")

        for width, scheme in ((1366, "light"), (1366, "dark"), (390, "light"), (390, "dark")):
            page.view(width, scheme)
            wide = []
            for name in [*PAGES, f"sessions/{done}", f"log/{done}"]:
                page.go(name)
                over = page.js("[...document.querySelectorAll('body *')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().right > document.documentElement.clientWidth + 1"
                               " && !e.closest('.skip')).map((e) => e.tagName + '.' + e.className).slice(0, 5)")
                if over or page.js("document.documentElement.scrollWidth > document.documentElement.clientWidth"):
                    wide.append((name, over))
                page.shot(f"{width}-{scheme}-{name.replace('/', '-')[:20]}")
            ok(not wide, f"không tràn ngang ở {width}px, {scheme}", wide)
        dark = page.js("getComputedStyle(document.body).backgroundColor")
        page.view(390, "light")
        ok(dark != page.js("getComputedStyle(document.body).backgroundColor"), "nền sáng và tối khác nhau", dark)
        ok(not page.errors, "mọi trang không có lỗi trên console", page.errors)

        page.view(1366, "light")
        page.go(f"sessions/{done}")
        ok(page.js("!!document.querySelector('.diff .add') && !!document.querySelector('.diff .del')"), "diff có màu thêm và bớt")
        page.go(f"sessions/{waiting}")
        page.js("document.activeElement.blur(); window.scrollTo(0, 0)")
        order = [page.tab() for _ in range(40)]
        for wanted in ("unlock", "refresh", "emergency", "Phiên", "Hủy task"):
            ok(wanted in order, f"phím Tab tới được: {wanted}", order)
        ok(page.js("(() => { document.getElementById('unlock').focus(); return getComputedStyle(document.activeElement).outlineStyle })()") != "none",
           "ô đang chọn nhìn thấy được")

        cancel = "[...document.querySelectorAll('button')].find((b) => b.textContent === 'Hủy task')"
        page.js(f"{cancel}.click()")
        page.wait("document.getElementById('result').textContent.includes('chỉ đọc')", "chỉ đọc: bấm Hủy task chỉ được nhắc mở khóa")
        ok(ntl("status", cwd=OTHER)["status"] == "WAITING_USER", "chỉ đọc: task chưa đổi")
        page.js("document.getElementById('unlock').focus()")
        page.press(" ", "Space", 32, " ")
        page.wait("document.getElementById('left').textContent.includes('còn')", "mở khóa bằng bàn phím")
        page.js(f"{cancel}.click()")
        page.wait("document.getElementById('confirm').open", "hỏi lại trước khi hủy")
        page.shot("confirm")
        page.js("document.getElementById('confirm-yes').click()")
        page.wait("document.getElementById('result').textContent.includes('Hủy task: xong')", "hủy task xong, có kết quả")
        ok(ntl("status", cwd=OTHER)["status"] == "PAUSED", "task đã hủy thật", ntl("status", cwd=OTHER))
        page.wait("!document.getElementById('page').hasAttribute('aria-busy') && document.getElementById('page').textContent.includes('tạm dừng')", "trang hiện trạng thái mới")
        page.shot("after-cancel")
        ok(not page.errors, "thao tác đổi không sinh lỗi console", page.errors)

        ok(ntl("dashboard", "stop")["stopped"], "tắt máy chủ")
        page.wait("!document.getElementById('banner').hidden && document.getElementById('banner').textContent.includes('Mất kết nối')", "trang báo mất kết nối", 20)
        page.shot("disconnected")
    finally:
        browser.terminate()
        browser.wait()
        ntl("dashboard", "stop")


try:
    main()
finally:
    shutil.rmtree(WORK, ignore_errors=True)
