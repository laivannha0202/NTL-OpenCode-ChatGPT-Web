"""Vừa đủ một terminal để đọc những gì TUI đang hiện. Dùng chung cho các bài thử lái OpenCode qua PTY."""
import codecs, fcntl, os, pty, re, select, signal, struct, termios, time

ROWS, COLS = 50, 160
SHOW = os.environ.get("NTL_SHOW")


def ok(condition, name, detail=""):
    print(("PASS " if condition else "FAIL ") + name + ("" if condition else f": {detail}"), flush=True)
    if not condition:
        raise SystemExit(1)


class Terminal:
    TOKEN = re.compile(r"\x1b\[([?>=<]?)([0-9;:]*)[ !$']*([@-~])|\x1b[\]P_^].*?(?:\x07|\x1b\\)|\x1b[()].|\x1b[^\[\]P_^]", re.S)

    def __init__(self, argv, cwd, env):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(cwd)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
            os.execve(argv[0], argv, env)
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

    def ready(self, seconds=60):
        """Ô nhập đã hiện và nhận phím. Sau khi OpenCode lên bản mới, bảng "What's new" che nó một lần."""
        end = time.time() + seconds
        while time.time() < end:
            self.pump(0.2)
            if "What's new in" in self.screen():
                self.keys("\x1b", 0.8)
            elif "Ask anything" in self.screen():
                self.pump(1)
                if "What's new in" not in self.screen():
                    return True
        return False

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
