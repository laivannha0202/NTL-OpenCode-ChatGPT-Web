#!/usr/bin/env python3
"""ntl setup và ntl browser với trình duyệt Chromium thật, không hiện cửa sổ, trên trang đăng nhập giả ở 127.0.0.1.

Cần bản debug của ntl: chỉ bản đó nhận địa chỉ thử. Dùng: scripts/browser_test.py [target/debug/ntl]
"""
import http.server, json, os, pathlib, shutil, subprocess, sys, tempfile, threading, time
from cases import skip
from terminal import ok

HERE = pathlib.Path(__file__).resolve().parent.parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "target/debug/ntl").resolve())
BROWSER = os.environ.get("NTL_TEST_BROWSER") or next(
    filter(None, map(shutil.which, ("google-chrome-stable", "chromium", "brave-browser-stable", "microsoft-edge-stable"))), None)
if not BROWSER:
    skip("chưa có trình duyệt họ Chromium")
    raise SystemExit(0)
if os.environ.get("NTL_INNER") != "1":
    os.environ["NTL_INNER"] = "1"
    os.execvp("bwrap", ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/",
                        "--proc", "/proc", "--", sys.executable, __file__, NTL])

WORK = pathlib.Path(tempfile.mkdtemp(prefix="ntl-br-"))
seen, chats, expire = [], [], [False]


class Site(http.server.BaseHTTPRequestHandler):
    """Lần đầu cấp cookie như một lần đăng nhập. Các lần sau chỉ ghi lại trình duyệt có gửi nó không."""

    def do_GET(self):
        if self.path.startswith("/c/"):
            chats.append(self.path)
        elif self.path != "/":
            self.send_error(404)
            return
        seen.append("signed_in" if "phien=1" in (self.headers.get("Cookie") or "") and not expire[0] else "signed_out")
        self.send_response(200)
        self.send_header("Set-Cookie", "phien=1; Max-Age=86400; HttpOnly")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"ok")

    def log_message(self, *_):
        pass


site = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
threading.Thread(target=site.serve_forever, daemon=True).start()
wrapper = WORK / "headless"
wrapper.write_text(f'#!/bin/sh\necho "$*" >> "{WORK}/argv"\nexec "{BROWSER}" --headless=new --disable-gpu --disable-background-networking "$@"\n')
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


def recovers():
    """ntl go khi thẻ vắng: đoạn chat đã lưu, không có thì cửa sổ cũ. Thẻ còn sống thì không đụng tới trình duyệt."""
    repo, state, link = WORK / "repo", WORK / "home/.local/state/ntl", "a" * 16
    subprocess.run([HERE / "scripts/fixture.sh", repo], check=True)
    fake = WORK / "bin/opencode"
    fake.parent.mkdir()
    fake.write_text(f"""#!/bin/sh
case "$1 $2" in
"--version ") echo "opencode v2.7.0" ;;
"models --standalone") echo ntl-web/auto; echo ntl-web/think ;;
"session list") printf '[{{"id":"ses_a","title":"cũ","directory":"{repo}"}},{{"id":"ses_moi","title":"mới","directory":"{repo}"}}]' ;;
*) sleep "$(cat {WORK}/open_s)" ;;
esac
""")
    fake.chmod(0o755)
    from opencode_fixture import seed_compat
    seed_compat(fake, state.parent)
    env = {**ENV, "PATH": f"{fake.parent}:/usr/bin:/bin"}
    run = lambda *a: subprocess.run([NTL, "--json", *a], env=env, cwd=repo, capture_output=True, text=True, timeout=120)
    project = json.loads(run("init").stdout)
    file, record = pathlib.Path(project["config"]), project["project"]
    file.write_text(json.dumps({**record, "share_acknowledged": True}))
    epoch = (state / "account-epoch").read_text() if (state / "account-epoch").exists() else ""
    at = int(time.time())
    round_ = {"turn_id": "t", "link_id": link, "workspace_id": "w", "session": "s", "task_id": "k", "card": "c", "conversation": None, "subject": None, "answered_at": at}
    (state / "web-proof.json").write_text(json.dumps({"auto": {"account_epoch": epoch, "last": round_, "confirmed": {"round": round_, "seen": "auto", "at": at}, "task_done_at": None}}))
    (state / "relay" / link).mkdir(parents=True, exist_ok=True)

    def card(silent, conversation="mot", pending=True):
        turn = {"id": "t", "key": "k", "state": "QUEUED", "text": "x", "token_sha256": "", "task_id": "k",
                "deadline": int(time.time()) + 900, "trail": [["QUEUED", int(time.time() * 1000)]]} if pending else None
        (state / "relay" / link / "link.json").write_text(json.dumps({"schema_version": 1, "link_id": link, "workspace_id": record["workspace_id"], "session": "ses_a", "mode": "auto", "created_at": at,
            "account_epoch": epoch, "code_sha256": "", "turn": turn, "card": {"secret_sha256": "", "mock": False, "seen_at": int(time.time()) - silent, "conversation": conversation}}))
    chat = f"{ENV['NTL_BROWSER_URL']}c/68a1b2c3-aaaa"
    (state / "relay" / link / "chat.json").write_text(json.dumps({"url": "https://chatgpt.com/c/68a1b2c3-aaaa", "conversation": "mot"}))
    argv = lambda: (WORK / "argv").read_text().splitlines()

    def go(seconds, *args):
        (WORK / "open_s").write_text(str(seconds))
        before = len(argv())
        out = run("go", "auto", *args)
        ok(out.returncode == 0, f"ntl go mở và đóng bình thường sau {seconds} giây", out)
        return argv()[before:]

    ntl("browser", "open")
    card(0)
    ok(go(3) == [], "thẻ còn sống: ntl go không mở cửa sổ hay thẻ nào")
    ntl("browser", "close")
    card(500, pending=False)
    ok(go(3) == [], "TUI rảnh, thẻ đã ghép vắng: không mở Brave cho đến khi có việc")
    card(0)
    began = time.time()
    lines = go(5)
    ok(len(lines) == 1 and lines[0].endswith(f"--app={chat}") and time.time() - began < 20, "trình duyệt vừa đóng: mở lại đoạn chat ngay, không chờ thẻ hết hạn", lines)
    ntl("browser", "close")
    (state / "relay" / link / "link.json").unlink()
    card(500)
    lines = go(26)
    ok(len(lines) == 1 and lines[0].endswith(f"--app={chat}") and "--restore-last-session" not in lines[0], "thẻ vắng, đã lưu đoạn chat: mở đúng đoạn đó trong cửa sổ riêng, một lần", lines)
    ok(go(24) == [], "vừa mở rồi: lần sau không mở chồng thêm")
    card(500, "hai")
    (WORK / "argv").write_text("")
    ntl("browser", "close")
    lines = go(24)
    ok(len(lines) == 1 and "--restore-last-session" in lines[0] and chat not in lines[0], "thẻ đã sang đoạn chat khác: liên kết cũ không được dùng, chỉ mở lại cửa sổ với các thẻ lần trước", lines)

    def waits(link, mode, session, chat=None, card=None):
        """Một liên kết có yêu cầu đang chờ thẻ. OpenCode của nó đã tắt, nhưng việc mở cửa sổ không xét điều đó."""
        folder, now = state / "relay" / link, int(time.time())
        folder.mkdir(exist_ok=True)
        turn = {"id": "t", "key": "k", "state": "QUEUED", "text": "x", "token_sha256": "", "task_id": "k", "deadline": now + 900, "trail": [["QUEUED", now * 1000]], "whole": True}
        (folder / "link.json").write_text(json.dumps({"schema_version": 1, "link_id": link, "workspace_id": record["workspace_id"], "session": session, "mode": mode, "created_at": at,
            "account_epoch": epoch, "code_sha256": "", "turn": turn, "card": card}))
        if chat:
            (folder / "chat.json").write_text(json.dumps({"url": f"https://chatgpt.com/c/{chat}", "conversation": "ba"}))
    old = {"secret_sha256": "", "mock": False, "seen_at": int(time.time()) - 500, "conversation": "ba", "begins_chats": True}
    # Mở bằng ntl go auto, rồi hỏi ở Think: đoạn chat Think là thứ cần mở, dù thẻ Auto cũng vắng.
    card(500, pending=False)
    waits("b" * 16, "think", "ses_a", "68a1b2c3-bbbb", old)
    ntl("browser", "close")
    lines = go(5)
    ok(len(lines) == 1 and lines[0].endswith("/c/68a1b2c3-bbbb"), "yêu cầu chờ ở Think: mở đúng đoạn chat Think, một cửa sổ", lines)
    shutil.rmtree(state / "relay" / ("b" * 16))
    # Repo mới ở Auto khi trình duyệt đã đóng: một đoạn chat Auto đã lưu là đủ để chở, không khôi phục mọi cửa sổ cũ.
    card(500, pending=False)
    kept = json.loads((state / "relay" / link / "link.json").read_text())
    kept["card"].update(begins_chats=True, subject="fixture-owner")
    (state / "relay" / link / "link.json").write_text(json.dumps(kept))
    waits("c" * 16, "auto", "ses_moi")
    ntl("browser", "close")
    lines = go(5)
    ok(len(lines) == 1 and lines[0].endswith(f"--app={chat}"), "phiên mới, trình duyệt đã đóng: chỉ mở một đoạn chat đã lưu", lines)
    # Phiên dùng cuối có đoạn chat do thẻ khác mở, chưa ai lưu địa chỉ: câu sau cũng đi qua thẻ khác, nên cũng chỉ cần một cửa sổ.
    card(500)
    waits("c" * 16, "auto", "ses_moi", card={**old, "seen_at": 0, "begins_chats": False})
    (state / "relay" / link / "link.json").write_text(json.dumps(kept))
    ntl("browser", "close")
    lines = go(5, "--session", "ses_moi")
    ok(len(lines) == 1 and lines[0].endswith(f"--app={chat}"), "đoạn chat của phiên chưa lưu địa chỉ: mở một đoạn chat Auto khác, không khôi phục mọi cửa sổ", lines)
    # Trình duyệt đang chạy nhưng không thẻ Auto nào sống, ví dụ vì chỉ đoạn chat Think được mở: vẫn phải mở đoạn chat Auto.
    shutil.rmtree(state / "relay" / ("c" * 16))
    card(500)
    ntl("browser", "close")
    # Trang của thẻ thuộc lần chạy trước, và câu hỏi cuối của nó tới máy sau khi trình duyệt mới đã chạy.
    time.sleep(2)
    ntl("browser", "open")
    kept["card"] |= {"seen_at": int(time.time()) + 1, "view": "cu", "loaded_at": int(time.time()) - 60}
    (state / "relay" / link / "link.json").write_text(json.dumps(kept))
    waits("c" * 16, "auto", "ses_moi")
    lines = go(5)
    ok(len(lines) == 1 and lines[0].endswith(f"--app={chat}"), "trình duyệt đang chạy mà thiếu thẻ Auto: mở đúng đoạn chat đã lưu", lines)
    shutil.rmtree(state / "relay" / ("c" * 16))
    # Màn hình khóa nằm ở terminal khác: trình duyệt mở lúc đó sẽ treo, nên phải chờ người dùng quay lại.
    screen = WORK / "tty"
    screen.write_text("tty8\n")
    env |= {"NTL_TTY": str(screen), "XDG_VTNR": "7"}
    card(500, "khoa")
    ntl("browser", "close")
    ok(go(6) == [], "màn hình đang khóa: ntl không mở trình duyệt")
    screen.write_text("tty7\n")
    ok(len(go(6)) == 1, "mở khóa: ntl mở lại cửa sổ")
    run("settings", "recover_windows", "off")
    card(500, "ba")
    ntl("browser", "close")
    ok(go(8) == [], "tắt recover_windows: ntl không tự mở gì")
    shown = json.loads(run("modes").stdout)["relay"][0]
    ok(shown["chat_saved"] is False and "chatgpt.com/c/" not in json.dumps(shown), "ntl modes không in liên kết")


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
    recovers()
finally:
    ntl("browser", "close")
    shutil.rmtree(WORK, ignore_errors=True)
