#!/usr/bin/env python3
"""Ctrl+V một bitmap trong terminal XFCE thật và terminal tích hợp của VS Code thật, tới yêu cầu đang chờ gửi. Không có ChatGPT, không gửi gì.

Dùng: scripts/terminals_test.py [ntl] [xfce|vscode]. Cần một phiên X, Xephyr, xclip. HOME, clipboard, cấu hình terminal đều tạm.
"""
import json, os, pathlib, shutil, subprocess, sys, tempfile, time
from cases import ok, skip
from gui_terminal import APPS, Display, GuiTerminal, version

HERE = pathlib.Path(__file__).resolve().parent.parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "target/release/ntl").resolve())
OPENCODE = shutil.which("opencode") or os.path.expanduser("~/.opencode/bin/opencode")
missing = [name for name in ("Xephyr", "xclip", "script", "dbus-run-session", *APPS.values()) if not shutil.which(name)]
if missing or not os.environ.get("DISPLAY"):
    skip(f"cần một phiên X và {', '.join(missing) or 'DISPLAY'}")
    raise SystemExit(0)
from PIL import Image
os.umask(0o077)

# The native negative control must never reach a real provider or a pre-existing server.
if not os.environ.get("NTL_TERMINAL_SANDBOX"):
    os.environ["NTL_TERMINAL_SANDBOX"] = "1"
    os.execvp("bwrap", ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/",
                        "--proc", "/proc", "--", sys.executable, __file__, NTL, *sys.argv[2:]])
if [line.split(":")[0].strip() for line in pathlib.Path("/proc/net/dev").read_text().splitlines() if ":" in line] != ["lo"]:
    raise SystemExit("không có mạng riêng cho terminal thử")


def run(app, display, work, mode):
    home, repo = work / "home", work / "dự án mới"
    home.mkdir(parents=True)
    env = {"PATH": f"{pathlib.Path(OPENCODE).parent}:/usr/bin:/bin", "HOME": str(home), "LANG": "C.UTF-8"}
    subprocess.run([HERE / "scripts/fixture.sh", repo], check=True, stdout=subprocess.DEVNULL)
    ntl = lambda *a: json.loads(subprocess.run([NTL, "--json", *a], cwd=repo, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL).stdout)
    ntl("init", "--test", "unit=python3 -m unittest discover -s tests")
    # Kích thước khác nhau, để biết ảnh nào là ảnh nào sau khi đã mã hóa lại.
    sizes = [(64, 40), (48, 80), (72, 72)]
    for n, size in enumerate(sizes):
        Image.new("RGB", size, (40 * n, 90, 200)).save(work / f"{n}.png")
    turn = lambda: next((l["last_turn"] for l in ntl("modes")["relay"] if l["last_turn"]), None)

    term = GuiTerminal(app, display, [NTL, "go", mode, "--trial", "--no-browser"], repo, env)
    app = f"{app}/{mode}"
    try:
        ok(term.wait("Đồng ý chia sẻ? [y/N]", 12), f"{app}: hỏi chia sẻ đúng repo mồi")
        term.keys("y\r", 0.6)
        ok(term.ready(), f"{app}: OpenCode mở trong cửa sổ terminal", "\n" + term.screen())
        term.pump(3)
        display.picture(work / "0.png")
        term.keys("\x16", 3)
        ok(term.wait("[Image 1]", 10), f"{app}: Ctrl+V đưa bitmap vào ô nhập", "\n" + term.screen())
        display.picture(work / "1.png")
        term.keys("\x16", 3)
        ok(term.wait("[Image 2]", 10), f"{app}: Ctrl+V lần hai là ảnh thứ hai", "\n" + term.screen())
        from live_v622 import UI_ASK
        term.paste_text(UI_ASK)
        ok(term.wait("[Pasted ~1 lines]", 8) and "[Image 2]" in term.screen(),
           f"{app}: dán yêu cầu tiếng Việt không mất ảnh đã chọn")
        term.keys("\r", 1)
        if mode == "think":
            ok(term.wait("WAITING_FOR_THINK", 15), f"{app}: lý do chặn hiện ở TUI", term.screen())
            ok(turn() is None, f"{app}: không tạo lượt, ghép hay chuyển hai ảnh sang Auto")
        else:
            end = time.time() + 30
            while not (now := turn()) and time.time() < end:
                term.pump(0.3)
            got = [(f["width"], f["height"]) for f in (now or {}).get("files", [])]
            ok(got == sizes[:2], f"{app}: yêu cầu đang chờ mang đúng hai ảnh, đúng thứ tự", got)
            ok(now["state"] == "QUEUED", f"{app}: chưa có gì được gửi đi", now["state"])
        term.pump(1.5)
        term.keys("\x1b", 0.4)
        term.keys("\x1b", 1)
        display.picture(work / "2.png")
        for char in "/ntl-paste":
            term.keys(char, 0.03)
        term.pump(0.8)
        term.keys("\r", 1)
        ok(term.wait("clipboard.png", 20), f"{app}: /ntl-paste đưa ảnh vào khay", "\n" + term.screen())
    finally:
        term.close()


def native(app, display, work):
    """No prompt: a global command plugin must not silently enable an unprotected provider."""
    home, repo = work / "home", work / "dự án mới"
    home.mkdir(parents=True)
    repo.mkdir()
    env = {"PATH": f"{pathlib.Path(OPENCODE).parent}:/usr/bin:/bin", "HOME": str(home), "LANG": "C.UTF-8"}
    cfg = home / ".config/opencode"
    cfg.mkdir(parents=True)
    (cfg / "opencode.json").write_text('{"update":"disable","share":"disabled"}')
    subprocess.run([NTL, "install"], env=env, cwd=repo, check=True, capture_output=True)
    term = GuiTerminal(app, display, ["opencode"], repo, env)
    try:
        ok(term.ready(), f"{app}: opencode chính chủ từ terminal mới, HOME mồi", term.screen())
        term.pump(2)
        for char in "/models":
            term.keys(char, 0.04)
        term.pump(1)
        term.keys("\r", 2)
        screen = term.screen()
        ok("model" in screen.lower() and "GPT Web Free" not in screen and "ntl-web/" not in screen,
           f"{app}: /models native không đăng ký provider NTL ngoài rào", screen)
    finally:
        term.close()


def main():
    for app in sys.argv[2:] or APPS:
        for mode in ("auto", "think", "native"):
            display, work = Display(), pathlib.Path(tempfile.mkdtemp(prefix="ntl-terminals-"))
            try:
                print(f"{app}: {version(app)}, DISPLAY {display.name}, phím qua XTEST", flush=True)
                if mode == "native":
                    native(app, display, work / mode)
                else:
                    run(app, display, work / mode, mode)
            finally:
                display.close()
                shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
