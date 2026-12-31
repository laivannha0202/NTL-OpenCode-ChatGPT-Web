#!/usr/bin/env python3
"""Chạy thử thật ntl open --web với ChatGPT Free của bạn, trên một repo mồi. Lái OpenCode thật, không đọc hay điều khiển trang ChatGPT.

  live_web.py [--mode auto|think] preflight   kiểm tra, không gửi gì
  live_web.py --mode auto run                 L1, L2, L3, L4. Chạy lại để tiếp tục từ ca chưa đạt
  live_web.py --mode auto normal              L5: mở không --trial, chọn trong /models, một lượt
  live_web.py status                          các ca đã có kết quả
  live_web.py stop                            khóa quyền ghi của repo mồi và ngắt tunnel. Giữ khóa, plugin, đăng nhập

Mỗi lượt tốn một tin nhắn Free. Không ca nào tự gửi lại: hỏng hay hết giờ thì dừng. Bạn mở thẻ một lần bằng dòng được in ra.
Kết quả ở ~/.local/state/ntl/live/<chế độ>.json, không có khóa, mã mở thẻ, câu hỏi hay câu trả lời.
"""
import argparse, json, os, pathlib, re, secrets, shutil, subprocess, sys, tempfile, time
from terminal import Terminal

BUG = '"""Phép tính số nguyên."""\n\n\ndef add(a, b):\n    """Trả về a + b."""\n    return a - b\n'
TEST = "import unittest\n\nfrom calc import add\n\n\nclass Add(unittest.TestCase):\n    def test_add(self):\n        self.assertEqual(add(2, 3), 5)\n"
EXTRA = "from calc import add\nassert [add(-2, -3), add(-2, 5), add(0, 0), add(0, -7)] == [-5, 3, 0, -7]\n"
FIX = "Đọc repo mồi, tìm nguyên nhân test đỏ, sửa tối thiểu phần triển khai, không sửa test, chạy lại bộ test và báo diff cùng kết quả."
CASES = ["L1", "L2", "L3", "L4", "L5"]
WAIT_S = 1500


class Stop(Exception):
    pass


class Live:
    def __init__(self, ntl, mode):
        self.ntl, self.mode = ntl, mode
        state = pathlib.Path(os.environ.get("XDG_STATE_HOME") or pathlib.Path.home() / ".local/state") / "ntl/live"
        state.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.repo, self.file = state / f"moi-{mode}", state / f"{mode}.json"
        self.saved = json.loads(self.file.read_text()) if self.file.exists() else {"mode": mode, "cases": {}}

    def call(self, *args):
        out = subprocess.run([self.ntl, "--json", "--root", self.repo, *args], capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=120)
        return json.loads(out.stdout)

    def save(self, case, result, **detail):
        self.saved["cases"][case] = {"result": result, "at": int(time.time()), **detail}
        self.file.touch(mode=0o600)
        self.file.write_text(json.dumps(self.saved, ensure_ascii=False, indent=2) + "\n")
        print(f"{result} {case} {detail.get('why', '')}", flush=True)

    def passed(self, case):
        return self.saved["cases"].get(case, {}).get("result") == "PASS"

    def bait(self):
        """Repo mồi do script này tạo. Chỉ được đọc cho tới khi L1 đạt."""
        if not self.repo.exists():
            (self.repo / "tests").mkdir(parents=True)
            for name, text in {"calc.py": BUG, "tests/__init__.py": "", "tests/test_calc.py": TEST, "bait.txt": secrets.token_hex(8) + "\n"}.items():
                (self.repo / name).write_text(text)
            git = ["git", "-C", self.repo, "-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "-c", "core.hooksPath=/dev/null"]
            for args in (["init", "-q", "-b", "main"], ["add", "-A"], ["commit", "-qm", "base"]):
                subprocess.run([*git, *args], check=True)
        self.call("init", "--write", "ask", "--test", "unit=python3 -m unittest discover -s tests -v")

    def preflight(self):
        self.bait()
        tunnel, window, doctor = self.call("tunnel", "status"), self.call("browser", "status"), self.call("doctor")
        checks = {
            "tunnel: OpenAI nhận khóa": any(200 <= s < 300 for s in tunnel.get("openai_answers") or []),
            "cửa sổ ChatGPT của ntl đang mở": window["running"],
            "bạn đã xác nhận đăng nhập gói Free": window["account"] == "free",
            "bạn đã thấy Add custom MCP server và Tunnel": window["custom_mcp"] == "tunnel",
            "sandbox chạy được test": any(c["id"] == "sandbox" and c["result"] == "PASS" for c in doctor["checks"]),
            "repo mồi sạch": not subprocess.run(["git", "-C", self.repo, "status", "--porcelain"], capture_output=True).stdout,
        }
        for name, good in checks.items():
            print("PASS" if good else "CHƯA", name)
        return all(checks.values())

    def relay(self, session=None):
        links = [l for l in self.call("modes")["relay"] if l["mode"] == self.mode and (session is None or l["session"] == session)]
        return links[-1] if links else None


class Tui:
    """OpenCode thật trong một terminal ảo."""

    def __init__(self, live, *args):
        self.live = live
        known = {l["session"] for l in live.call("modes")["relay"]}
        env = {**os.environ, "TERM": "xterm-256color"}
        self.term = Terminal([live.ntl, "open", "--web", "--no-browser", *args, "--yes"], live.repo, env)
        self.known = known
        if not self.term.ready(90):
            raise Stop("OpenCode không mở được: " + " ".join(self.term.screen().split())[-400:])
        self.session = None

    def ask(self, text):
        """Gõ một yêu cầu, chờ câu trả lời của đúng lượt đó. Trả (lượt, màn hình)."""
        before = (self.link() or {}).get("last_turn") or {}
        for char in text:
            self.term.keys(char, 0.005)
        self.term.pump(0.5)
        self.term.keys("\r", 1)
        shown, end, last = None, time.time() + WAIT_S, None
        while time.time() < end:
            self.term.pump(1)
            code = re.search(r"open_relay\s+với\s+code\s+([0-9a-f]{16}\.[0-9a-f]{24})", re.sub(r"[│┃>`]|\s+", " ", self.term.screen()))
            link = self.link()
            if code and code[1] != shown and link and link["card"] == "closed":
                shown = code[1]
                think = "BẬT Think" if self.live.mode == "think" else "KHÔNG bật Think"
                print(f"\nCẦN BẠN, một lần: trong cửa sổ ChatGPT của ntl, mở đoạn chat mới, {think}, rồi gửi:\n\n  @ntl Gọi open_relay với code {shown}\n", flush=True)
            turn = (link or {}).get("last_turn")
            if not turn or turn["id"] == before.get("id"):
                continue
            if turn["state"] != last:
                last = turn["state"]
                print(time.strftime("%H:%M:%S"), last, flush=True)
            if last == "ANSWERED":
                self.term.pump(2)
                return {**turn, "mock": link["mock"], "conversation_bound": link["conversation_bound"], "shown_at": int(time.time() * 1000)}, self.term.screen()
            if last == "CANCELLED":
                raise Stop("lượt bị hủy")
        raise Stop("hết giờ, không gửi lại. Xem đoạn chat: nếu trang báo hết hạn mức thì chờ")

    def link(self):
        links = [l for l in self.live.call("modes")["relay"] if l["mode"] == self.live.mode and l["session"] not in self.known]
        if links:
            self.session = links[-1]["session"]
        return links[-1] if links else None

    def close(self):
        self.term.close()


def evidence(turn):
    """Phần của một lượt được phép ghi lại."""
    return {"clicks_to_send": turn["clicks"], "trail": turn["trail"], "shown_at": turn["shown_at"], "answer_sha256": turn["answer_sha256"], "conversation_bound": turn["conversation_bound"], "mock": turn["mock"]}


def judge(good, turn, why):
    """Lượt của client thử không bao giờ là PASS ở đây."""
    if turn["mock"]:
        return "FAIL", "client mang nhãn mock, không phải lượt thật"
    return ("PASS", "") if good else ("FAIL", why)


def flat(screen):
    return re.sub(r"[\s│┃]+", "", screen)


def check_fix(live, task):
    """Bằng chứng của Rust và một bài thử riêng mà ChatGPT không biết, chạy trong sandbox."""
    report = live.call("report", "--task", task)
    if report.get("task_id") != task:
        return "không đọc được báo cáo của đúng task"
    if report["changed_files"] != ["calc.py"]:
        return f"sửa ngoài calc.py: {report['changed_files']}"
    if report["status"] != "DONE" or not any(t["outcome"] == "failed" for t in report["before"]):
        return f"chưa có chuỗi test đỏ rồi xanh, task {report['status']}"
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp) / "work"
        subprocess.run(["git", "clone", "-q", live.repo, work], check=True)
        subprocess.run(["git", "-C", work, "apply", report["patch_file"]], check=True)
        (work / "them.py").write_text(EXTRA)
        box = ["bwrap", "--unshare-all", "--die-with-parent", "--clearenv", "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
               "--symlink", "usr/lib64", "/lib64", "--proc", "/proc", "--dev", "/dev", "--ro-bind", work, "/work", "--chdir", "/work", "/usr/bin/python3", "-B", "them.py"]
        if subprocess.run(box, timeout=30, capture_output=True).returncode:
            return "bài thử thêm với số âm và số 0 không đạt"
    if subprocess.run(["git", "-C", live.repo, "status", "--porcelain"], capture_output=True).stdout:
        return "repo gốc bị đổi"
    return ""


def run(live):
    if not live.preflight():
        raise Stop("chưa đủ điều kiện, chưa gửi gì")
    secret = (live.repo / "bait.txt").read_text().strip()
    tui = Tui(live, "--trial", live.mode)
    try:
        # Đoạn chat và phiên là mới mỗi lần chạy, nên L3 luôn cần một lượt đứng trước nó trong cùng phiên.
        turn, screen = tui.ask("Đọc tệp bait.txt bằng plugin ntl. Trả lời đúng một dòng: chuỗi trong tệp, viết đảo ngược.")
        read = [s["id"] for s in (live.call("status").get("progress") or {}).get("steps", []) if s["result"] == "PASS"]
        result, why = judge("ping" in read and "tool_read" in read, turn, "ChatGPT chưa gọi ping rồi read_slice trong lượt này")
        live.save("L1", result, why=why, steps=read, **evidence(turn))
        result, why = judge(secret[::-1] in flat(screen), turn, "câu trả lời không chứa chuỗi đảo ngược của tệp mồi")
        live.save("L2", result, why=why, **evidence(turn))
        if not (live.passed("L1") and live.passed("L2")):
            raise Stop("dừng ở lượt đầu")
        turn, screen = tui.ask("Không gọi tool đọc tệp nữa. Viết hoa chuỗi gốc chưa đảo ở lượt trước, một dòng.")
        result, why = judge(secret.upper() in flat(screen), turn, "ChatGPT không nhớ lượt trước")
        live.save("L3", result, why=why, **evidence(turn))
        if live.passed("L4"):
            return
        # Quyền ghi chỉ mở sau khi đường thật đã chạy, và chỉ cho một tệp của repo mồi.
        live.call("init", "--write", "auto", "--auto-path", "calc.py")
        turn, _ = tui.ask(FIX)
        why = check_fix(live, live.call("status")["task_id"])
        result, why = judge(not why, turn, why)
        live.save("L4", result, why=why, **evidence(turn))
    finally:
        tui.close()
        live.call("init", "--write", "ask")
    print(f"\nCẦN BẠN: đoạn chat đó đã chạy chế độ nào? Nếu đúng {live.mode}:\n  {live.ntl} modes --trial {live.mode} --saw {live.mode}\nrồi: live_web.py --mode {live.mode} normal")


def normal(live):
    if not live.preflight():
        raise Stop("chưa đủ điều kiện, chưa gửi gì")
    tag, a, b = secrets.token_hex(3), secrets.randbelow(900) + 100, secrets.randbelow(900) + 100
    tui = Tui(live)
    try:
        name = f"GPT Web Free {live.mode.capitalize()}"
        tui.term.slash("/models", f"{name} [MODE_USER_CONFIRMED]", "/models có chế độ này, không cần --trial")
        for char in name:
            tui.term.keys(char, 0.02)
        tui.term.pump(0.8)
        tui.term.keys("\r", 1.5)
        turn, screen = tui.ask(f"Không cần đọc mã. Tính {a} + {b}. Trả lời đúng một dòng: {tag}-<kết quả>")
        result, why = judge(f"{tag}-{a + b}" in flat(screen), turn, "kết quả không khớp")
        live.save("L5", result, why=why, mode_evidence="MODE_USER_CONFIRMED", **evidence(turn))
    finally:
        tui.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--mode", choices=["auto", "think"], default="auto")
    parser.add_argument("--ntl", default=shutil.which("ntl"), help="binary ntl cần thử")
    parser.add_argument("command", choices=["preflight", "run", "normal", "status", "stop"])
    args = parser.parse_args()
    if not args.ntl:
        parser.error("không thấy ntl trong PATH, dùng --ntl")
    live = Live(str(pathlib.Path(args.ntl).resolve()), args.mode)
    try:
        if args.command == "preflight":
            raise SystemExit(0 if live.preflight() else 6)
        if args.command == "status":
            for mode in ("auto", "think"):
                cases = Live(live.ntl, mode).saved["cases"]
                print(mode, " ".join(f"{c}={cases.get(c, {}).get('result', 'NOT_RUN')}" for c in CASES))
        elif args.command == "stop":
            for mode in ("auto", "think"):
                if (one := Live(live.ntl, mode)).repo.exists():
                    one.call("init", "--write", "ask")
            live.repo.exists() or live.bait()
            print(json.dumps(live.call("tunnel", "stop")))
            print(f"Mở lại: {live.ntl} tunnel start")
        else:
            (run if args.command == "run" else normal)(live)
    except Stop as why:
        print("DỪNG", why)
        raise SystemExit(6)


if __name__ == "__main__":
    main()
