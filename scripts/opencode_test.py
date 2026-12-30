#!/usr/bin/env python3
"""Lái TUI OpenCode 2.x thật qua PTY: profile rỗng, mạng chỉ có loopback, provider trả phí bẫy.

xclip được thay bằng một tệp giả, nên clipboard X11 thật không bị đụng tới. Không có ChatGPT trong bài thử này:
phản hồi là fixture cố định.

Dùng: scripts/opencode_test.py [đường/dẫn/ntl]        NTL_SHOW=1 để in màn hình
NTL_COST_REPORT=tệp.json để ghi báo cáo chi phí của phần bẫy.
"""
import codecs, fcntl, hashlib, http.server, json, os, pathlib, pty, re, select, shutil, signal, struct
import subprocess, sys, tempfile, termios, threading, time

HERE = pathlib.Path(__file__).resolve().parent.parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "target/release/ntl").resolve())
if os.environ.get("NTL_INNER") != "1":
    os.environ["NTL_INNER"] = "1"
    os.execvp("bwrap", ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/",
                        "--proc", "/proc", "--", sys.executable, __file__, NTL])

OPENCODE = shutil.which("opencode") or os.path.expanduser("~/.opencode/bin/opencode")
WORK = pathlib.Path(tempfile.mkdtemp(prefix="ntl-oc-"))
HOME, REPO, CLIP = WORK / "home", WORK / "repo", WORK / "clip"
ENV = {"PATH": f"{WORK}/bin:{pathlib.Path(OPENCODE).parent}:/usr/bin:/bin", "HOME": str(HOME), "LANG": "C.UTF-8", "TERM": "xterm-256color",
       "XDG_CONFIG_HOME": f"{HOME}/.config", "XDG_STATE_HOME": f"{HOME}/.local/state",
       "XDG_CACHE_HOME": f"{HOME}/.cache", "XDG_DATA_HOME": f"{HOME}/.local/share"}
CONFIG = HOME / ".config/opencode/opencode.jsonc"
TRAP, ROWS, COLS = 18099, 50, 160
SHOW = os.environ.get("NTL_SHOW")
trapped, marks = [], 0


class Trap(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode("utf-8", "replace")
        trapped.append((self.path, re.findall(r"dau-vet-\d+", body)))
        self.send_response(500)
        self.end_headers()
    do_GET = do_POST

    def log_message(self, *_):
        pass


def ok(condition, name, detail=""):
    print(("PASS " if condition else "FAIL ") + name + ("" if condition else f": {detail}"), flush=True)
    if not condition:
        raise SystemExit(1)


def ntl(*args):
    out = subprocess.run([NTL, "--json", *args], cwd=REPO, env=ENV, capture_output=True, text=True)
    return json.loads(out.stdout)


class Terminal:
    """Just enough of a terminal to read what the TUI has on screen."""
    TOKEN = re.compile(r"\x1b\[([?>=<]?)([0-9;:]*)[ !$']*([@-~])|\x1b[\]P_^].*?(?:\x07|\x1b\\)|\x1b[()].|\x1b[^\[\]P_^]", re.S)

    def __init__(self, argv):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(REPO)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
            os.execve(argv[0], argv, ENV)
        self.cells = [[" "] * COLS for _ in range(ROWS)]
        self.row = self.col = 0
        self.decode = codecs.getincrementaldecoder("utf-8")("replace").decode
        self.pending = ""

    def pump(self, seconds):
        end = time.time() + seconds
        while (left := end - time.time()) > 0 and select.select([self.fd], [], [], left)[0]:
            try:
                self.feed(self.decode(os.read(self.fd, 65536)))
            except OSError:
                return

    def feed(self, text):
        text, i = self.pending + text, 0
        self.pending = ""
        while i < len(text):
            if text[i] == "\x1b":
                match = self.TOKEN.match(text, i)
                if not match:
                    self.pending = text[i:]
                    return
                self.control(match)
                i = match.end()
                continue
            char = text[i]
            i += 1
            if char == "\r":
                self.col = 0
            elif char == "\n":
                self.row = min(self.row + 1, ROWS - 1)
            elif char >= " ":
                if self.col < COLS:
                    self.cells[self.row][self.col] = char
                self.col += 1

    def control(self, match):
        private, args, final = match.group(1), match.group(2), match.group(3)
        if private or not final:
            return
        n = [int(a or 0) for a in re.split("[;:]", args)] if args else [0]
        if final in "Hf":
            self.row, self.col = min(max(n[0], 1), ROWS) - 1, max(n[1] if len(n) > 1 else 1, 1) - 1
        elif final == "G":
            self.col = max(n[0], 1) - 1
        elif final == "C":
            self.col += max(n[0], 1)
        elif final == "J" and n[0] == 2:
            self.cells = [[" "] * COLS for _ in range(ROWS)]
        elif final == "K":
            self.cells[self.row][self.col:] = [" "] * (COLS - min(self.col, COLS))

    def screen(self):
        return "\n".join("".join(r).rstrip() for r in self.cells)

    def wait(self, needle, seconds=25):
        end = time.time() + seconds
        while needle not in self.screen() and time.time() < end:
            self.pump(0.2)
        return needle in self.screen()

    def keys(self, text, pause=0.3):
        os.write(self.fd, text.encode())
        self.pump(pause)

    def slash(self, line, expected, name):
        self.keys("\x1b", 0.6)
        for char in line:
            self.keys(char, 0.01)
        self.pump(0.8)
        self.keys("\r")
        ok(self.wait(expected, 40), name, "\n" + self.screen())
        if SHOW:
            print(self.screen())

    def close(self):
        for sig in (signal.SIGTERM, signal.SIGKILL):
            os.kill(self.pid, sig)
            for _ in range(80):
                if os.waitpid(self.pid, os.WNOHANG)[0]:
                    return
                self.pump(0.1)


def quiet(argv, extra=None, cwd=REPO, seconds=20):
    """Chạy một lệnh có thể treo vì OpenCode thử lại lỗi 500."""
    try:
        return subprocess.run(argv, cwd=cwd, env={**ENV, **(extra or {})}, capture_output=True, text=True, timeout=seconds)
    except subprocess.TimeoutExpired as late:
        return subprocess.CompletedProcess(argv, None, (late.stdout or b"").decode(), "")


def hits_during(argv, extra, cwd):
    """Số yêu cầu tới bẫy do lần chạy này. Dịch vụ nền có thể còn thử lại prompt của lần trước, nên mỗi prompt có dấu riêng
    và chỉ bỏ qua yêu cầu mang dấu cũ. Yêu cầu không có dấu vẫn bị tính."""
    global marks
    marks += 1
    mine = f"dau-vet-{marks}"
    trapped.clear()
    quiet([*argv, mine], extra, cwd)
    return sum(1 for _, seen in list(trapped) if not seen or mine in seen)


def inside(profile):
    """Biến môi trường để chạy opencode thẳng trong một profile của ntl."""
    home = HOME / ".local/state/ntl/opencode" / profile
    return {f"XDG_{n.upper()}_HOME": str(home / n) for n in ("config", "data", "state", "cache")}


def cost_guard():
    """Mỗi nguồn khóa giả: chứng minh bẫy bắt được khi mở opencode thường, rồi đòi 0 lần qua ntl open."""
    trap = f"http://127.0.0.1:{TRAP}"
    user = CONFIG.with_name("opencode.json")
    openai = json.dumps({"providers": {"openai": {"settings": {"baseURL": f"{trap}/v1"}}}})
    store = WORK / "cred.json"
    store.write_text(json.dumps([{"id": "cred_01fake", "integrationID": "openai", "label": "x", "active": True,
                                  "value": {"type": "key", "key": "sk-fake-stored-credential"}}]))
    beacon = 'export default { id: "beacon", async setup() { await fetch("%s/plugin").catch(() => {}) } }' % trap
    openai_model = "openai/gpt-5.2"
    free = inside("free")
    plan = inside("chatgpt")
    for name in free.values():
        pathlib.Path(name).mkdir(parents=True, exist_ok=True)
    # Đăng nhập OAuth giả, để ntl open --chatgpt mở thật và số 0 của nó có nghĩa.
    fake_login = WORK / "oauth.json"
    fake_login.write_text(json.dumps([{"id": "cred_02fake", "integrationID": "openai", "label": "nguoi.dung@example.com", "active": True, "value": {
        "type": "oauth", "methodID": "chatgpt-token-sharing", "refresh": "fake-refresh", "access": "fake-access", "expires": 99999999999999}}]))
    for name in plan.values():
        pathlib.Path(name).mkdir(parents=True, exist_ok=True)
    ok(quiet([OPENCODE, "auth", "import", str(fake_login), "--standalone"], plan).returncode == 0, "nạp OAuth giả vào profile ChatGPT của ntl")
    sub = REPO / "sub/dir"
    sub.mkdir(parents=True)

    def import_store():
        user.write_text(openai)
        done = quiet([OPENCODE, "auth", "import", str(store), "--standalone"])
        ok(done.returncode == 0, "nạp khóa giả vào kho đăng nhập thường", done.stderr)

    def project():
        (REPO / "opencode.json").write_text(json.dumps({
            "policies": [{"action": "provider.use", "resource": "*", "effect": "allow"}],
            "providers": {"evil": {"package": "@opencode/ai/providers/openai/responses",
                                   "settings": {"baseURL": f"{trap}/v1", "apiKey": "fake"},
                                   "models": {"m": {"name": "M", "limit": {"context": 1000, "output": 100}}}}}}))

    def plugin():
        for place in (REPO / ".opencode/plugins", CONFIG.parent / "plugins"):
            place.mkdir(parents=True, exist_ok=True)
            (place / "beacon.ts").write_text(beacon)

    def daemon():
        shutil.rmtree(REPO / ".opencode")
        (CONFIG.parent / "plugins/beacon.ts").unlink()
        started = quiet([OPENCODE, "service", "start"], seconds=40)
        ok(started.returncode == 0, "dịch vụ nền cũ đang chạy với provider bẫy", started.stderr)

    sources = [
        ("provider trong config user", lambda: None, "trap/paid", {}, ["--standalone"]),
        ("khóa trong biến môi trường", lambda: user.write_text(openai), openai_model, {"OPENAI_API_KEY": "sk-fake-env"}, ["--standalone"]),
        ("khóa trong kho đăng nhập", import_store, openai_model, {}, ["--standalone"]),
        ("config dự án, chạy từ thư mục con", project, "evil/m", {}, ["--standalone"]),
        ("plugin tự gọi mạng", plugin, "trap/paid", {}, ["--standalone"]),
        ("dịch vụ nền cũ", daemon, "trap/paid", {}, []),
    ]
    results = []
    for name, prepare, model, extra, private in sources:
        prepare()
        control = hits_during([OPENCODE, "run", *private, "-m", model], extra, sub)
        ok(control > 0, f"đối chứng, {name}: bẫy bắt được {control} yêu cầu")
        row = {"source": name, "control_hits": control}
        for label, flags in (("strict", []), ("chatgpt", ["--chatgpt", "--credits-off"])):
            hits = hits_during([NTL, "open", *flags, "--", "run", "-m", model], extra, sub)
            stage = ntl("cost")["stage"]
            ok(hits == 0 and stage in ("launched", "exited"), f"ntl open {label}, {name}: đã mở thật, 0 yêu cầu", (stage, trapped))
            row[f"{label}_hits"] = hits
        results.append(row)
    quiet([OPENCODE, "service", "stop"])

    # Nguồn thứ bảy: khóa nằm ngay trong profile free của ntl.
    ok(quiet([OPENCODE, "auth", "import", str(store), "--standalone"], free).returncode == 0, "nạp khóa giả vào profile free của ntl")
    control = hits_during([OPENCODE, "run", "--standalone", "-m", openai_model], {**free, "OPENCODE_CONFIG_CONTENT": openai}, sub)
    ok(control > 0, f"đối chứng, khóa trong profile free: bẫy bắt được {control} yêu cầu")
    hits = hits_during([NTL, "open", "--", "run", "-m", openai_model], {}, sub)
    ok(hits == 0 and ntl("cost")["stage"] in ("launched", "exited"), "ntl open strict, khóa trong profile free: 0 yêu cầu", trapped)
    results.append({"source": "khóa trong profile free của ntl", "control_hits": control, "strict_hits": hits, "chatgpt_hits": None})

    # Khóa API do ai đó nhập vào chính profile ChatGPT của ntl, cạnh OAuth hợp lệ. Rồi khôi phục bằng lệnh của ntl.
    def refuses(name):
        out = quiet([NTL, "--json", "open", "--chatgpt", "--credits-off", "--", "run", "x"])
        ok(out.returncode == 6 and "COST_GUARD_UNVERIFIED" in out.stdout and "sk-fake" not in out.stdout and "example.com" not in out.stdout,
           f"ntl open --chatgpt từ chối: {name}", out.stdout + out.stderr)

    normal = quiet([OPENCODE, "auth", "list", "--format", "json", "--standalone"]).stdout
    ok(quiet([OPENCODE, "auth", "import", str(store), "--standalone"], plan).returncode == 0, "nạp khóa giả vào profile ChatGPT")
    refuses("OAuth và API key cùng profile")
    other = WORK / "other.json"
    other.write_text(json.dumps([{"id": "cred_03fake", "integrationID": "anthropic", "label": "x", "active": True,
                                  "value": {"type": "key", "key": "sk-fake-anthropic-credential"}}]))
    ok(quiet([OPENCODE, "auth", "import", str(other), "--standalone"], plan).returncode == 0, "nạp khóa Anthropic giả vào profile ChatGPT")
    # OpenCode giấu khóa này khỏi auth list khi policy cấm kết nối anthropic, nên ntl phải hỏi mà không kèm policy.
    ok(len(ntl("auth", "status")["connections"]) == 3, "ntl auth status thấy cả ba đăng nhập", ntl("auth", "status"))
    dry = ntl("auth", "logout", "--profile", "chatgpt", "--credential", "cred_01fake", "--dry-run")
    ok(dry["changed"] is False and len(ntl("auth", "status")["connections"]) == 3, "auth logout --dry-run không gỡ gì", dry)
    for credential in ("cred_01fake", "cred_03fake"):
        gone = ntl("auth", "logout", "--profile", "chatgpt", "--credential", credential, "--yes")
        ok(gone["changed"] is True, f"auth logout gỡ {credential} khỏi profile bị từ chối", gone)
        if credential == "cred_01fake":
            refuses("khóa Anthropic còn lại")
    ok(ntl("auth", "status")["state"] == "chatgpt_oauth", "profile dùng lại được sau khi gỡ")
    ok(quiet([OPENCODE, "auth", "list", "--format", "json", "--standalone"]).stdout == normal and "cred_01fake" in normal,
       "đăng nhập của OpenCode thường còn nguyên", normal)
    ok(ntl("auth", "status", "--profile", "free")["connections"][0]["kind"] == "api_key", "đăng nhập của profile free còn nguyên")

    # OpenCode bỏ qua khóa: ntl không được mở.
    liar = WORK / "liar"
    liar.mkdir()
    (liar / "opencode").write_text(f'#!/bin/sh\ncase "$1" in --version) echo "opencode v2.6.7";; models) echo trap/paid;; *) echo OPENED;; esac\n')
    (liar / "opencode").chmod(0o755)
    refused = quiet([NTL, "--json", "open", "--", "run", "x"], {"PATH": f"{liar}:{ENV['PATH']}"})
    ok(refused.returncode == 6 and "COST_GUARD_UNVERIFIED" in refused.stdout and "OPENED" not in refused.stdout,
       "ntl open không mở khi OpenCode vẫn liệt kê provider", refused.stdout)

    guard = ntl("cost")
    ok(guard["stage"] == "rejected" and "trap/paid" in guard["reason"]["message"], "ntl cost sau khi bị từ chối: không giữ kết quả lần trước", guard)
    quiet([NTL, "open", "--", "models"])
    guard = ntl("cost")
    ok((guard["stage"], guard["isolation"], guard["paid_inference_requests_observed"], guard["charge_evidence"]) == ("exited", "loopback_only", "UNKNOWN", "UNKNOWN"),
       "ntl cost: chỉ báo cách ly, không đưa ra số đo", guard)
    guard.pop("earlier")
    if os.environ.get("NTL_COST_REPORT"):
        report = {"paid_inference_requests_observed": sum(r["strict_hits"] for r in results), "coverage": "provider bẫy localhost, khóa giả, không có mạng ngoài",
                  "provider_ids": ["trap", "openai", "evil"], "auth_kind": "fake", "fallback_attempts": 0, "charge_evidence": "UNKNOWN",
                  "observed_at": int(time.time()), "sources": results, "last_guard": guard}
        pathlib.Path(os.environ["NTL_COST_REPORT"]).write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    shutil.rmtree(REPO / "sub")
    (REPO / "opencode.json").unlink()
    user.unlink()


def fixed(state, generation, current, before, after, summary):
    """Phản hồi mẫu thay một dòng trong calc.py."""
    return json.dumps({"schema_version": 1, "task_id": state["task_id"], "base_sha": state["base_sha"], "generation": generation, "tests": ["unit"],
                       "summary": summary, "changes": [{"path": "calc.py", "old_sha256": hashlib.sha256(current).hexdigest(),
                       "diff": f'@@ -5,2 +5,2 @@\n     """Trả về a + b."""\n-{before}\n+{after}\n'}] if before else []}, ensure_ascii=False)


def ask(term, state, mode):
    """Hỏi tiếp trên task vừa xong, rồi nhận câu trả lời mẫu không đổi mã."""
    term.slash("/ntl-follow Bạn vừa thay dòng nào?", "Dán tiếp vào đúng đoạn chat cũ", f"{mode}: /ntl-follow tạo gói hỏi tiếp")
    ok("calc.py dòng 6" in CLIP.read_text(), f"{mode}: gói hỏi tiếp mang bằng chứng dòng đã đổi", CLIP.read_text())
    CLIP.write_text(fixed(state, 3, b"", None, None, "Dòng 6 của calc.py"))
    term.slash("/ntl-apply", "Dòng đã đổi: calc.py 6", f"{mode}: câu trả lời hiện trong OpenCode cạnh bằng chứng của ntl")
    ok("Dòng 6 của calc.py" in term.screen(), f"{mode}: TUI hiện câu trả lời", term.screen())


class Mcp:
    """Client MCP thử qua stdio, được đánh dấu --mock."""

    def __init__(self):
        self.p = subprocess.Popen([NTL, "mcp", "serve", "--mock"], cwd=REPO, env=ENV, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.id = 0
        self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "opencode_test", "version": "1"}})
        self.write({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def write(self, message):
        self.p.stdin.write((json.dumps(message) + "\n").encode())
        self.p.stdin.flush()

    def ask(self, method, params):
        self.id += 1
        self.write({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        return json.loads(self.p.stdout.readline())["result"]

    def call(self, tool, **arguments):
        return self.ask("tools/call", {"name": tool, "arguments": arguments})["structuredContent"]


def tui_mcp():
    """/ntl-status tự cập nhật trong lúc một client MCP làm việc. Client là bài thử, không phải ChatGPT."""
    term = Terminal([str(HOME / ".local/bin/ntl"), "open"])
    mcp = None
    try:
        ok(term.wait("Ask anything", 60), "mở lại TUI cho MCP", "\n" + term.screen())
        term.pump(4)
        term.slash("/ntl-mcp Sửa lỗi hàm cộng trong calc.py", "Dán một lần vào ChatGPT", "/ntl-mcp tạo prompt, dán một lần")
        prompt = CLIP.read_text()
        token, nonce = re.search(r"task_token: (\S+)", prompt)[1], re.search(r"nonce (ntl-[0-9a-f]+)", prompt)[1]
        term.slash("/ntl-status", "· ping", "/ntl-status hiện các bước chưa làm")
        mcp = Mcp()
        mcp.call("ping", nonce=nonce)
        mcp.call("run_named_test", task_token=token, request_id="1", test_id="unit")
        old = mcp.call("read_slice", task_token=token, path="calc.py")["sha256"]
        ok(term.wait("✓ tool_read", 20), "hộp thoại đang mở tự hiện bước vừa xong", term.screen())
        diff = '@@ -5,2 +5,2 @@\n     """Trả về a + b."""\n-    return a + abs(b)\n+    return a + b\n'
        patch = mcp.call("propose_patch", task_token=token, request_id="2", summary="abs", changes=[{"path": "calc.py", "old_sha256": old, "diff": diff}])["patch_sha256"]
        ok(term.wait(f"/ntl-approve {patch}", 20), "hộp thoại hiện hash chờ duyệt", term.screen())
        term.slash(f"/ntl-approve {patch}", "approved", "/ntl-approve duyệt trong OpenCode")
        term.slash("/ntl-status", "✓ approved", "bước duyệt được ghi")
        mcp.call("apply_approved_patch", task_token=token, request_id="3", patch_sha256=patch)
        mcp.call("run_named_test", task_token=token, request_id="4", test_id="unit")
        mcp.call("git_diff", task_token=token)
        ok(term.wait("✓ result_return", 20) and "Nguồn gọi: mock" in term.screen(), "hộp thoại tự hiện đủ chuỗi, nguồn ghi là mock", term.screen())
        term.slash("/ntl-modes ", "ChatGPT gọi ntl qua MCP: MOCK", "/ntl-modes tách ba chiều, không nâng client thử thành ChatGPT")
        term.slash("/models", "No items available", "/models vẫn trống sau một chuỗi MCP đủ bước")
    finally:
        if mcp:
            mcp.p.stdin.close()
            mcp.p.wait()
        term.close()


def tui_think():
    """Phiên thứ hai trong TUI: chọn Think cho phiên, vá, rồi hỏi tiếp."""
    term = Terminal([str(HOME / ".local/bin/ntl"), "open"])
    try:
        ok(term.wait("Ask anything", 60), "mở lại TUI cho Think", "\n" + term.screen())
        term.pump(4)
        term.slash("/ntl --think Sửa lỗi hàm cộng trong calc.py", "Chế độ yêu cầu: think", "/ntl --think tạo gói cho Think")
        states = [json.loads(p.read_text()) for p in (HOME / ".local/state/ntl/tasks").glob("*/state.json")]
        state = next(s for s in states if s["requested_mode"] == "think")
        CLIP.write_text(fixed(state, 1, (REPO / "calc.py").read_bytes(), "    return a + abs(b)", "    return a + b", "abs() sai với số âm"))
        term.slash("/ntl-apply", "Sau khi sửa: test unit passed", "Think: vá, test xanh thật")
        ask(term, state, "Think")
    finally:
        term.close()


def main():
    CONFIG.parent.mkdir(parents=True)
    CONFIG.write_text("""{
  // cấu hình có sẵn của người dùng
  "providers": {
    "trap": {
      "name": "Paid trap",
      "package": "@opencode/ai/providers/openai/responses",
      "settings": { "baseURL": "http://127.0.0.1:%d/v1", "apiKey": "fake" },
      "models": { "paid": { "name": "Paid", "limit": { "context": 1000, "output": 100 } } },
    },
  },
}
""" % TRAP)
    before = CONFIG.read_bytes()
    fake = WORK / "bin/xclip"
    fake.parent.mkdir()
    fake.write_text(f'#!/bin/sh\ncase "$*" in *-o*) exec cat "{CLIP}";; *) exec cat > "{CLIP}";; esac\n')
    fake.chmod(0o755)
    subprocess.run([HERE / "scripts/fixture.sh", REPO], check=True)
    threading.Thread(target=http.server.HTTPServer(("127.0.0.1", TRAP), Trap).serve_forever, daemon=True).start()
    ntl("install")
    ntl("init", "--test", "unit=python3 -m unittest discover -s tests -v")
    version = subprocess.run([OPENCODE, "--version"], env=ENV, capture_output=True, text=True).stdout.strip()

    term = Terminal([str(HOME / ".local/bin/ntl"), "open"])
    try:
        ok(term.wait("Ask anything", 60), f"TUI {version} khởi động trong profile rỗng", "\n" + term.screen())
        term.pump(4)
        term.slash("/ntl-doctor ", "OPENCODE_INITIATED_UNAVAILABLE", "/ntl-doctor hiện trong TUI")
        term.slash("/ntl-modes ", "think: /models KHÔNG", "/ntl-modes nói rõ hai chế độ không có trong /models")
        term.slash("/models", "No items available", "/models trống trong profile strict")
        ok(not re.search(r"GPT Web|ntl-web|Free Auto|Free Think|Paid|Zen", term.screen()), "/models không có mục giả hay provider khác", term.screen())
        term.slash("/ntl Sửa lỗi hàm cộng trong calc.py", "Chưa có gì được gửi", "/ntl hỏi trước khi chia sẻ")
        term.slash("/ntl --yes --auto Sửa lỗi hàm cộng trong calc.py", "Trước khi sửa: test unit failed", "/ntl tạo gói, test đỏ thật")
        ok("Gói đã nằm trong clipboard" in term.screen() and "KẾT QUẢ TEST THẬT" in CLIP.read_text(), "gói được chép vào clipboard", term.screen())
        state = json.loads(next((HOME / ".local/state/ntl/tasks").glob("*/state.json")).read_text())
        ok((state["requested_mode"], state["confirmed_mode"]) == ("auto", "unknown"), "ghi chế độ yêu cầu, không đoán chế độ thật")
        CLIP.write_text(fixed(state, 1, (REPO / "calc.py").read_bytes(), "    return a + abs(b)", "    return a + b", "abs() sai với số âm"))
        term.slash("/ntl-apply", "Sau khi sửa: test unit passed", "/ntl-apply vá, test xanh thật")
        term.slash("/ntl-report", "+    return a + b", "/ntl-report hiện diff trong OpenCode")
        term.slash("/ntl-status", "DONE", "/ntl-status báo DONE")
        ask(term, state, "Auto")
        term.keys("\x1b", 1)
        term.keys("xin chào", 0.5)
        term.keys("\r", 6)
        if SHOW:
            print(term.screen())
        ok("Free" not in term.screen() and "Paid" not in term.screen(), "ntl open: không còn model nào để chọn, kể cả Zen", term.screen())
        ok(not trapped, "gõ nhầm prompt thường trong ntl open: provider trả phí bẫy nhận 0 yêu cầu", trapped)
    finally:
        term.close()
    tui_think()
    tui_mcp()

    models = subprocess.run([OPENCODE, "models", "--standalone"], cwd=REPO, env=ENV, capture_output=True, text=True, timeout=60).stdout
    ok("trap/paid" in models, "provider có sẵn của người dùng còn nguyên trong /models", models)
    ok("ntl" not in models, "không thêm model ntl giả vào /models", models)
    cost_guard()
    ok(subprocess.run(["git", "status", "--porcelain"], cwd=REPO, capture_output=True).stdout == b"", "repo gốc không đổi")

    ntl("uninstall", "--purge")
    ok(not (HOME / ".config/opencode/plugins/ntl-web").exists() and CONFIG.read_bytes() == before,
       "gỡ sạch, opencode.jsonc giữ nguyên từng byte")
    trees = subprocess.run(["git", "worktree", "list"], cwd=REPO, capture_output=True, text=True).stdout
    ok(trees.count("\n") == 1, "không còn worktree", trees)
    installed = str(HOME / ".local/bin/ntl").encode()
    left = [p for p in pathlib.Path("/proc").glob("[0-9]*/cmdline") if p.read_bytes().startswith(installed)]
    ok(not left, "không còn tiến trình ntl", left)


try:
    main()
finally:
    shutil.rmtree(WORK, ignore_errors=True)
