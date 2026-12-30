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
        for label, flags in (("strict", []), ("chatgpt", ["--chatgpt"])):
            hits = hits_during([NTL, "open", *flags, "--", "run", "-m", model], extra, sub)
            ok(hits == 0, f"ntl open {label}, {name}: 0 yêu cầu", trapped)
            row[f"{label}_hits"] = hits
        results.append(row)
    quiet([OPENCODE, "service", "stop"])

    # Khóa API do ai đó nhập vào chính profile ChatGPT của ntl.
    profile = HOME / ".local/state/ntl/opencode/chatgpt"
    inside = {f"XDG_{n.upper()}_HOME": str(profile / n) for n in ("config", "data", "state", "cache")}
    ok(quiet([OPENCODE, "auth", "import", str(store), "--standalone"], inside).returncode == 0, "nạp khóa giả vào profile ChatGPT")
    refused = quiet([NTL, "--json", "open", "--chatgpt"])
    ok(refused.returncode == 6 and "COST_GUARD_UNVERIFIED" in refused.stdout and "sk-fake" not in refused.stdout,
       "ntl open --chatgpt từ chối API key đã lưu", refused.stdout + refused.stderr)

    # OpenCode bỏ qua khóa: ntl không được mở.
    liar = WORK / "liar"
    liar.mkdir()
    (liar / "opencode").write_text(f'#!/bin/sh\ncase "$1" in models) echo trap/paid;; *) echo OPENED;; esac\n')
    (liar / "opencode").chmod(0o755)
    refused = quiet([NTL, "--json", "open", "--", "run", "x"], {"PATH": f"{liar}:{ENV['PATH']}"})
    ok(refused.returncode == 6 and "COST_GUARD_UNVERIFIED" in refused.stdout and "OPENED" not in refused.stdout,
       "ntl open không mở khi OpenCode vẫn liệt kê provider", refused.stdout)

    ok(ntl("cost")["paid_inference_requests_observed"] == "UNKNOWN", "ntl cost sau --chatgpt: UNKNOWN, vì không quan sát mạng")
    quiet([NTL, "open", "--", "models"])
    guard = ntl("cost")
    ok(guard["paid_inference_requests_observed"] == 0 and guard["charge_evidence"] == "UNKNOWN", "ntl cost: 0 trong phạm vi đo, hóa đơn UNKNOWN", guard)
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
