"""Trình duyệt họ Chromium không giao diện, profile tạm, điều khiển qua DevTools. Chỉ cho trang của bài thử, không bao giờ cho cửa sổ ChatGPT."""
import base64, json, os, socket, struct, subprocess, time, urllib.request


def launch(browser, profile, env):
    """Trả (tiến trình, địa chỉ của tab đầu). Trang không gọi được tên miền nào."""
    process = subprocess.Popen([browser, "--headless=new", f"--user-data-dir={profile}", "--remote-debugging-port=0", "--no-first-run", "--disable-gpu", "--disable-background-networking",
                                "--no-default-browser-check", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1", "about:blank"], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    active, end = profile / "DevToolsActivePort", time.time() + 30
    while not (active.exists() and active.read_text().count("\n")):
        assert time.time() < end and process.poll() is None, "trình duyệt không mở cổng điều khiển"
        time.sleep(0.05)
    port = active.read_text().split()[0]
    targets = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=10))
    return process, next(t for t in targets if t["type"] == "page")["webSocketDebuggerUrl"]


class Tab:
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
