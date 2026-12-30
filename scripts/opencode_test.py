#!/usr/bin/env python3
"""Lái TUI OpenCode 2.x thật qua PTY: profile rỗng, mạng chỉ có loopback, provider trả phí bẫy.

xclip được thay bằng một tệp giả, nên clipboard X11 thật không bị đụng tới. Không có ChatGPT trong bài thử này:
phản hồi là fixture cố định.

Dùng: scripts/opencode_test.py [đường/dẫn/ntl]        NTL_SHOW=1 để in màn hình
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
ENV = {"PATH": f"{WORK}/bin:{pathlib.Path(OPENCODE).parent}:/usr/bin:/bin", "HOME": str(HOME), "LANG": "C.UTF-8", "TERM": "xterm-256color", "CLIP": str(CLIP),
       "XDG_CONFIG_HOME": f"{HOME}/.config", "XDG_STATE_HOME": f"{HOME}/.local/state",
       "XDG_CACHE_HOME": f"{HOME}/.cache", "XDG_DATA_HOME": f"{HOME}/.local/share"}
CONFIG = HOME / ".config/opencode/opencode.jsonc"
TRAP, ROWS, COLS = 18099, 50, 160
SHOW = os.environ.get("NTL_SHOW")
trapped = []


class Trap(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        trapped.append(self.path)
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
    fake.write_text('#!/bin/sh\ncase "$*" in *-o*) exec cat "$CLIP";; *) exec cat > "$CLIP";; esac\n')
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
        term.slash("/ntl Sửa lỗi hàm cộng trong calc.py", "Chưa có gì được gửi", "/ntl hỏi trước khi chia sẻ")
        term.slash("/ntl --yes --auto Sửa lỗi hàm cộng trong calc.py", "Trước khi sửa: test unit failed", "/ntl tạo gói, test đỏ thật")
        ok("Gói đã nằm trong clipboard" in term.screen() and "KẾT QUẢ TEST THẬT" in CLIP.read_text(), "gói được chép vào clipboard", term.screen())
        state = json.loads(next((HOME / ".local/state/ntl/tasks").glob("*/state.json")).read_text())
        ok((state["requested_mode"], state["confirmed_mode"]) == ("auto", "unknown"), "ghi chế độ yêu cầu, không đoán chế độ thật")
        reply = {"schema_version": 1, "task_id": state["task_id"], "base_sha": state["base_sha"], "generation": 1, "tests": ["unit"],
                 "summary": "abs() sai với số âm", "changes": [{"path": "calc.py",
                 "old_sha256": hashlib.sha256((REPO / "calc.py").read_bytes()).hexdigest(),
                 "diff": '@@ -5,2 +5,2 @@\n     """Trả về a + b."""\n-    return a + abs(b)\n+    return a + b\n'}]}
        CLIP.write_text(json.dumps(reply, ensure_ascii=False))
        term.slash("/ntl-apply", "Sau khi sửa: test unit passed", "/ntl-apply vá, test xanh thật")
        term.slash("/ntl-report", "+    return a + b", "/ntl-report hiện diff trong OpenCode")
        term.slash("/ntl-status", "DONE", "/ntl-status báo DONE")
        term.keys("\x1b", 1)
        term.keys("xin chào", 0.5)
        term.keys("\r", 6)
        if SHOW:
            print(term.screen())
        ok("Free" not in term.screen() and "Paid" not in term.screen(), "ntl open: không còn model nào để chọn, kể cả Zen", term.screen())
        ok(not trapped, "gõ nhầm prompt thường trong ntl open: provider trả phí bẫy nhận 0 yêu cầu", trapped)
    finally:
        term.close()

    models = subprocess.run([OPENCODE, "models", "--standalone"], cwd=REPO, env=ENV, capture_output=True, text=True, timeout=60).stdout
    ok("trap/paid" in models, "provider có sẵn của người dùng còn nguyên trong /models", models)
    ok("ntl" not in models, "không thêm model ntl giả vào /models", models)
    # Repo không tin cậy cố mở lại provider bị chặn.
    (REPO / "opencode.json").write_text('{"policies":[{"action":"provider.use","resource":"*","effect":"allow"}]}')
    for flags in ([], ["--chatgpt"]):
        listed = subprocess.run([NTL, "open", *flags, "--", "models"], cwd=REPO, env=ENV, capture_output=True, text=True, timeout=60).stdout
        ok("Error" not in listed and "trap/" not in listed and "opencode/" not in listed, f"ntl open {' '.join(flags)}: provider khác bị chặn dù repo có policy allow", listed)
        try:
            subprocess.run([NTL, "open", *flags, "--", "run", "-m", "trap/paid", "x"], cwd=REPO, env=ENV, capture_output=True, timeout=20)
        except subprocess.TimeoutExpired:
            pass
        ok(not trapped, f"ntl open {' '.join(flags)}: ép chọn model trả phí vẫn 0 yêu cầu", trapped)
    (REPO / "opencode.json").unlink()
    user_policy = CONFIG.with_name("opencode.json")
    user_policy.write_text('{"policies":[{"action":"provider.use","resource":"trap","effect":"allow"}]}')
    refused = subprocess.run([NTL, "--json", "open"], cwd=REPO, env=ENV, capture_output=True, text=True, timeout=60)
    ok(refused.returncode == 6 and "trap/paid" in refused.stdout, "ntl open từ chối mở khi cấu hình user vẫn cho provider khác", refused.stdout)
    user_policy.unlink()
    # Đối chứng: cùng cấu hình, một prompt thường phải rơi vào bẫy. Nếu không, số 0 ở trên vô nghĩa.
    try:
        subprocess.run([OPENCODE, "run", "--standalone", "-m", "trap/paid", "x"], cwd=REPO, env=ENV, capture_output=True, timeout=20)
    except subprocess.TimeoutExpired:
        pass  # OpenCode đang thử lại lỗi 500
    ok(trapped, "đối chứng: prompt thường với model bẫy thì bẫy bắt được")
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
