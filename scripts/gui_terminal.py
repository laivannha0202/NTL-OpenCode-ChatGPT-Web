"""OpenCode trong một cửa sổ terminal thật, trên một X server lồng có bàn phím và clipboard riêng.

Phím đi qua XTEST tới cửa sổ, nên chính ứng dụng terminal quyết định Ctrl+V nghĩa là gì. Màn hình đọc từ bản ghi của `script`, chạy giữa
terminal và OpenCode. Clipboard, cấu hình terminal và cấu hình VS Code của người dùng không bị đọc hay ghi.
"""
import ctypes, json, os, pathlib, re, shlex, shutil, signal, subprocess, tempfile, time
import terminal

KEYS = {"\r": "Return", "\x1b": "Escape", " ": "space", "-": "minus", "/": "slash", ".": "period", ",": "comma"}
APPS = {"xfce": "xfce4-terminal", "vscode": "code"}


def version(app):
    out = subprocess.run([APPS[app], "--version"], capture_output=True, text=True).stdout
    return next((line for line in out.splitlines() if re.search(r"\d+\.\d+\.\d+", line)), "?")


class Display:
    def __init__(self, size="1280x860"):
        # Ask X for an unused display. Never attach the test keyboard or clipboard to
        # an existing server if another session concurrently claims a display number.
        import select
        reader, writer = os.pipe()
        try:
            self.server = subprocess.Popen(["Xephyr", "-displayfd", str(writer), "-screen", size, "-title", "ntl-terminal-thu"],
                                           pass_fds=(writer,), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        finally:
            os.close(writer)
        with os.fdopen(reader, "rb") as pipe:
            number = pipe.readline(20).strip() if select.select([pipe], [], [], 10)[0] else b""
        if not number.isdigit() or self.server.poll() is not None:
            self.server.terminate()
            self.server.wait()
            raise RuntimeError("không cấp được display Xephyr riêng")
        self.name = ":" + number.decode("ascii")
        self.x, self.test, self.owner = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXtst.so.6"), None
        self.x.XOpenDisplay.restype = ctypes.c_void_p
        self.x.XDefaultRootWindow.restype = self.x.XStringToKeysym.restype = ctypes.c_ulong
        self.d = ctypes.c_void_p(self.x.XOpenDisplay(self.name.encode()))
        if not self.d:
            raise RuntimeError("không mở được Xephyr")

    def key(self, keysym, *held):
        code = lambda name: self.x.XKeysymToKeycode(self.d, ctypes.c_ulong(self.x.XStringToKeysym(name.encode())))
        codes = [code(k) for k in (*held, keysym)]
        for c in codes:
            self.test.XTestFakeKeyEvent(self.d, c, 1, 0)
        for c in reversed(codes):
            self.test.XTestFakeKeyEvent(self.d, c, 0, 0)
        self.x.XFlush(self.d)

    def focus(self):
        """Không có trình quản lý cửa sổ nào ở đây, nên trao bàn phím cho cửa sổ lớn nhất."""
        root, parent, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_uint()
        children = ctypes.POINTER(ctypes.c_ulong)()
        top = ctypes.c_ulong(self.x.XDefaultRootWindow(self.d))
        self.x.XQueryTree(self.d, top, ctypes.byref(root), ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count))
        best = (0, None)
        for i in range(count.value):
            g = [ctypes.c_ulong(), ctypes.c_int(), ctypes.c_int(), ctypes.c_uint(), ctypes.c_uint(), ctypes.c_uint(), ctypes.c_uint()]
            self.x.XGetGeometry(self.d, ctypes.c_ulong(children[i]), *map(ctypes.byref, g))
            best = max(best, (g[3].value * g[4].value, children[i]))
        if best[1] and best[0] > 10000:
            # Cửa sổ có thể chưa hiện; lỗi X mặc định sẽ dừng chương trình nên chờ nó ổn định trước khi gọi.
            self.x.XSetInputFocus(self.d, ctypes.c_ulong(best[1]), 1, 0)
            self.x.XFlush(self.d)
        return best[0]

    def picture(self, png):
        """Đặt đúng một bitmap vào clipboard của riêng X server này."""
        if self.owner:
            self.owner.kill()
        env = {"PATH": "/usr/bin:/bin", "DISPLAY": self.name}
        self.owner = subprocess.Popen(["xclip", "-quiet", "-selection", "clipboard", "-t", "image/png", "-i", str(png)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.6)
        targets = subprocess.run(["xclip", "-selection", "clipboard", "-t", "TARGETS", "-o"], env=env, capture_output=True, text=True).stdout.split()
        if "image/png" not in targets or "UTF8_STRING" in targets:
            raise RuntimeError(f"clipboard thử không chỉ chứa bitmap: {targets}")

    def close(self):
        for process in (self.owner, self.server):
            if process:
                process.kill()
                process.wait()


class GuiTerminal(terminal.Terminal):
    """Cùng cách dùng như Terminal, nhưng phím đi qua ứng dụng `app`."""

    def __init__(self, app, display, argv, cwd, env):
        self.display, self.work = display, pathlib.Path(tempfile.mkdtemp(prefix="ntl-gui-"))
        log, size, run = self.work / "log", self.work / "size", self.work / "chay.sh"
        run.write_text(f"#!/bin/sh\ncd {shlex.quote(str(cwd))}\nstty size > {shlex.quote(str(size))}\nexec script -qfec {shlex.quote(shlex.join(map(str, argv)))} {shlex.quote(str(log))}\n")
        run.chmod(0o755)
        home = self.work / "home"
        home.mkdir()
        # Ứng dụng terminal có HOME rỗng của nó; OpenCode bên trong nhận lại môi trường của bài thử.
        inner = " ".join(f"{k}={shlex.quote(v)}" for k, v in env.items() if k not in ("DISPLAY", "TERM", "DBUS_SESSION_BUS_ADDRESS"))
        start = self.work / "mo.sh"
        start.write_text(f"#!/bin/sh\nexport {inner}\nexec {shlex.quote(str(run))}\n")
        start.chmod(0o755)
        outer = {"PATH": "/usr/bin:/bin", "HOME": str(home), "LANG": "C.UTF-8", "DISPLAY": display.name, "XDG_RUNTIME_DIR": str(self.work)}
        if app == "xfce":
            command = ["dbus-run-session", "--", "xfce4-terminal", "--disable-server", "--geometry=150x44+0+0", "-x", str(start)]
        else:
            project, data = self.work / "mo", self.work / "code"
            (project / ".vscode").mkdir(parents=True)
            (data / "User").mkdir(parents=True)
            (data / "User/settings.json").write_text(json.dumps({"task.allowAutomaticTasks": "on", "security.workspace.trust.enabled": False, "workbench.startupEditor": "none", "telemetry.telemetryLevel": "off",
                                                                 "update.mode": "none", "extensions.autoCheckUpdates": False, "workbench.enableExperiments": False, "chat.disableAIFeatures": True}))
            (project / ".vscode/tasks.json").write_text(json.dumps({"version": "2.0.0", "tasks": [{"label": "ntl", "type": "process", "command": str(start), "runOptions": {"runOn": "folderOpen"},
                                                                                                  "presentation": {"reveal": "always", "focus": True, "panel": "new", "echo": False}, "problemMatcher": []}]}))
            command = ["dbus-run-session", "--", "code", "--wait", "--new-window", f"--user-data-dir={data}", f"--extensions-dir={self.work / 'ext'}", "--disable-extensions", "--disable-gpu", "--skip-welcome", "--skip-release-notes", str(project)]
        self.app = subprocess.Popen(command, env=outer, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        end = time.time() + 60
        while not (size.exists() and size.read_text().strip() and log.exists()):
            if time.time() > end:
                self.close()
                raise RuntimeError(f"{app}: lệnh trong terminal không chạy")
            time.sleep(0.2)
        self.rows, self.cols = map(int, size.read_text().split())
        terminal.ROWS, terminal.COLS = self.rows, self.cols
        self.cells = [[" "] * self.cols for _ in range(self.rows)]
        self.row = self.col = 0
        self.decode, self.pending = __import__("codecs").getincrementaldecoder("utf-8")("replace").decode, ""
        self.log = open(log, "rb")
        self.log.readline()  # dòng đầu do `script` viết
        time.sleep(1)
        display.focus()

    def pump(self, seconds):
        end = time.time() + seconds
        while True:
            if text := self.log.read(65536):
                self.feed(self.decode(text))
            elif time.time() >= end:
                return
            else:
                time.sleep(min(0.05, max(0, end - time.time())))

    def paste_text(self, text):
        # Only the nested test display; the bitmap has already been accepted by OpenCode.
        display = self.display
        if display.owner:
            display.owner.kill()
            display.owner.wait()
        with tempfile.NamedTemporaryFile(dir=self.work) as file:
            file.write(text.encode())
            file.flush()
            env = {"PATH": "/usr/bin:/bin", "DISPLAY": display.name}
            display.owner = subprocess.Popen(["xclip", "-quiet", "-selection", "clipboard", "-t", "UTF8_STRING", "-i", file.name],
                                             env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            end = time.monotonic() + 3
            while time.monotonic() < end:
                read = subprocess.run(["xclip", "-selection", "clipboard", "-t", "UTF8_STRING", "-o"],
                                      env=env, capture_output=True, timeout=2)
                if read.returncode == 0 and read.stdout == text.encode():
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("Không xác minh được clipboard chữ của Xephyr")
        display.focus()
        display.key("v", "Control_L", "Shift_L")
        self.pump(0.5)

    def keys(self, text, pause=0.3):
        if text == "\x16":
            self.display.focus()
            self.display.key("v", "Control_L")
        else:
            for char in text:
                self.display.key(KEYS.get(char, char))
                time.sleep(0.012)
        self.pump(pause)

    def close(self):
        for sig in (signal.SIGTERM, signal.SIGKILL):
            # Cả nhóm của ứng dụng; VS Code sinh nhiều tiến trình con, nhận ra bằng thư mục riêng của lần chạy.
            mine = [int(p.name) for p in pathlib.Path("/proc").glob("[0-9]*") if self.owns(p)]
            for pid in mine:
                try:
                    os.kill(pid, sig)
                except ProcessLookupError:
                    pass
            time.sleep(1)
        self.app.wait()
        shutil.rmtree(self.work, ignore_errors=True)

    def owns(self, process):
        try:
            return str(self.work).encode() in (process / "cmdline").read_bytes() + (process / "environ").read_bytes()
        except OSError:
            return False
