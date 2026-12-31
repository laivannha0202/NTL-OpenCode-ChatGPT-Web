#!/usr/bin/env python3
"""Chạy thử thật ntl open --web với ChatGPT Free của bạn, trên một repo mồi. Lái OpenCode thật, không đọc hay điều khiển trang ChatGPT.

  live_web.py [--mode auto|think] preflight   kiểm tra, không gửi gì
  live_web.py --mode auto run                 L1, L2, L3, L4. Chạy lại để tiếp tục từ ca chưa đạt, trong đoạn chat còn mở thẻ
  live_web.py --mode auto normal              L5: mở không --trial, chọn trong /models, một lượt
  live_web.py isolate                         L6: hai thẻ Auto và Think đang mở, hai lượt cùng lúc, hủy lượt Auto
  live_web.py go                              hai lượt mỗi chế độ qua ntl go, trong đoạn chat đã ghép, rồi đổi thứ tự hai repo. 6 tin nhắn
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
CASES = ["L1", "L2", "L3", "L4", "L5", "L6"]
WAIT_S = 1500


class Stop(Exception):
    pass


class Live:
    def __init__(self, ntl, mode, session=None):
        self.ntl, self.mode, self.session = ntl, mode, session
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
            "tunnel: OpenAI nhận khóa và vẫn trả lời": tunnel["ready"] and any(200 <= s < 300 for s in tunnel.get("openai_answers") or []),
            "cửa sổ ChatGPT của ntl đang mở": window["running"],
            "bạn đã xác nhận đăng nhập gói Free": window["account"] == "free",
            "bạn đã thấy Add custom MCP server và Tunnel": window["custom_mcp"] == "tunnel",
            "sandbox chạy được test": any(c["id"] == "sandbox" and c["result"] == "PASS" for c in doctor["checks"]),
            "repo mồi sạch": not subprocess.run(["git", "-C", self.repo, "status", "--porcelain"], capture_output=True).stdout,
        }
        for name, good in checks.items():
            print("PASS" if good else "CHƯA", name)
        return all(checks.values())

    def links(self, report=None):
        """Mọi phiên của đúng repo và chế độ này. `ntl modes` liệt kê cả phiên của dự án khác."""
        report = report or self.call("modes")
        if not report["workspace_id"]:
            raise Stop("repo mồi không còn được tin cậy")
        return [l for l in report["relay"] if l["workspace_id"] == report["workspace_id"] and l["mode"] == self.mode]

    def relay(self, session=None, proof=True):
        """Phiên có thẻ thật đang mở và đang rảnh, để đi tiếp trong đó. Không chọn đại khi có nhiều."""
        report = self.call("modes")
        missing = next(m for m in report["modes"] if m["mode"] == self.mode).get("missing")
        links = self.links(report)
        if proof and missing:
            raise Stop(f"chưa dùng được {self.mode}: {missing}")
        free = lambda l: l["card"] == "open" and l["mock"] is False and not l["remote"] and l["turn"] in (None, "ANSWERED", "CANCELLED")
        links = [l for l in links if free(l) and session in (None, l["session"])]
        if len(links) > 1:
            raise Stop("nhiều phiên cùng có thẻ đang mở, chọn một bằng --session: " + ", ".join(l["session"] for l in links))
        return links[0] if links else None


class Tui:
    """OpenCode thật trong một terminal ảo."""

    def __init__(self, live, *args, session=None, go=False):
        self.live, self.session, self.pairings = live, session, 0
        self.known = {l["session"] for l in live.links()} - {session}
        env, began = {**os.environ, "TERM": "xterm-256color"}, time.time()
        command = ["go", live.mode] if go else ["open", "--web", "--no-browser", *args, "--yes", *(["--", "--session", session] if session else [])]
        self.term = Terminal([live.ntl, *command], live.repo, env)
        # Phiên cũ không có chữ mời gõ, chỉ có tên model dưới ô nhập.
        if not (self.term.wait("GPT Web Free", 90) if session else self.term.ready(90)):
            raise Stop("OpenCode không mở được: " + " ".join(self.term.screen().split())[-400:])
        self.open_s = round(time.time() - began, 1)
        self.term.pump(3)

    def type(self, text):
        for char in text:
            self.term.keys(char, 0.005)
        self.term.pump(0.5)
        self.term.keys("\r", 1)

    def ask(self, text):
        """Gõ một yêu cầu, chờ câu trả lời của đúng lượt đó. Trả (lượt, màn hình)."""
        before = (self.link() or {}).get("last_turn") or {}
        # Phiên mở lại còn hiện mã của lần ghép trước. Đó không phải lời mời ghép mới.
        codes = lambda: re.findall(r"open_relayvớicode([0-9a-f]{16}\.[0-9a-f]{24})", re.sub(r"[│┃>`\s]", "", self.term.screen()))
        shown = set(codes())
        self.type(text)
        end, last = time.time() + WAIT_S, None
        while time.time() < end:
            self.term.pump(1)
            code = next((c for c in codes() if c not in shown), None)
            link = self.link()
            if code and link and link["card"] == "closed":
                shown.add(code)
                self.pairings += 1
                think = "BẬT Think" if self.live.mode == "think" else "KHÔNG bật Think"
                print(f"\nCẦN BẠN, một lần: trong cửa sổ ChatGPT của ntl, mở đoạn chat mới, {think}, rồi gửi:\n\n  @ntl Gọi open_relay với code {code}\n", flush=True)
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
        links = [l for l in self.live.links() if (l["session"] == self.session if self.session else l["session"] not in self.known)]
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


def judge_read(live, turn):
    """L1 theo hồ sơ mà Rust ghi cho đúng task của lượt đó."""
    progress = live.call("status", "--task", turn["task_id"]).get("progress") or {}
    read = [s["id"] for s in progress.get("steps", []) if s["result"] == "PASS"]
    good = "ping" in read and "tool_read" in read and progress.get("origin") != "mock"
    result, why = judge(good, turn, "ChatGPT chưa gọi ping rồi read_slice trong lượt này")
    live.save("L1", result, why=why, steps=read, **evidence(turn))


def run(live):
    if not live.preflight():
        raise Stop("chưa đủ điều kiện, chưa gửi gì")
    secret = (live.repo / "bait.txt").read_text().strip()
    # Lần trước dừng giữa chừng mà thẻ còn mở: làm tiếp trong đúng phiên và đoạn chat đó, không gửi lại ca đã đạt.
    old = live.relay(live.session, proof=False)
    if old and old["turn"] == "ANSWERED" and live.passed("L2") and not live.passed("L1"):
        judge_read(live, {**old["last_turn"], "mock": old["mock"], "conversation_bound": old["conversation_bound"], "shown_at": live.saved["cases"]["L2"]["shown_at"]})
    old = old if live.passed("L1") and live.passed("L2") else None
    tui = Tui(live, "--trial", live.mode, session=old and old["session"])
    try:
        if not old:
            turn, screen = tui.ask("Đọc tệp bait.txt bằng plugin ntl. Trả lời đúng một dòng: chuỗi trong tệp, viết đảo ngược.")
            judge_read(live, turn)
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
        why = check_fix(live, turn["task_id"])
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
    # Thẻ còn mở thì dùng lại phiên của nó, để không phải ghép thêm một đoạn chat.
    old = live.relay(live.session)
    tui = Tui(live, session=old and old["session"])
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


def windows(live):
    """Số cửa sổ của trình duyệt ntl, đếm qua trình quản lý cửa sổ. None khi máy không có wmctrl."""
    pid = live.call("browser", "status")["pid"]
    if not pid or not shutil.which("wmctrl"):
        return None if pid else 0
    rows = subprocess.run(["wmctrl", "-lp"], capture_output=True, text=True).stdout.splitlines()
    return sum(row.split()[2] == str(pid) for row in rows)


def resume(ntl):
    """Nghiệm thu theo thao tác: ntl go, gõ, nhận. Đo những gì máy này thấy được; cuộn, đăng nhập và duyệt trên web thì hỏi người dùng."""
    lives = {mode: Live(ntl, mode) for mode in ("auto", "think")}
    for live in lives.values():
        live.saved["go"] = []
    for step, mode in enumerate(("auto", "think", "think", "auto")):
        live = lives[mode]
        old = live.relay()
        alive = old is not None
        if not alive:
            print(f"CẦN BẠN: mở lại đoạn chat {mode} trong cửa sổ ChatGPT của ntl và cuộn tới thẻ NTL. Script chờ, không tự ghép.", flush=True)
        # Phiên mà ntl go phải chọn: phiên có thẻ đang mở, hoặc phiên thật duy nhất của repo.
        paired = [l["session"] for l in live.links() if l["mock"] is False]
        session = old["session"] if old else paired[0] if len(paired) == 1 else None
        if not session:
            raise Stop(f"{mode}: không rõ phải tiếp tục phiên nào, chưa gửi gì")
        before = windows(live)
        tui = Tui(live, session=session, go=True)
        try:
            for turn_no in range(2 if step < 2 else 1):
                tag, a, b = secrets.token_hex(3), secrets.randbelow(900) + 100, secrets.randbelow(900) + 100
                began = time.time()
                turn, screen = tui.ask(f"Không cần đọc mã. Tính {a} + {b}. Trả lời đúng một dòng: {tag}-<kết quả>")
                result, why = judge(f"{tag}-{a + b}" in flat(screen), turn, "kết quả không khớp")
                after = windows(live)
                row = {"result": result, "why": why, "order": step + 1, "turn": "mở lại" if turn_no == 0 else "tiếp theo", "card_alive_before": alive, "pairings_shown": tui.pairings,
                       "clicks_to_send": turn["clicks"], "new_windows": None if None in (before, after) else after - before, "open_s": tui.open_s if turn_no == 0 else None,
                       "answer_s": round(time.time() - began, 1), "at": int(time.time())}
                live.saved["go"].append(row)
                live.save("GO", "PASS" if all(r["result"] == "PASS" for r in live.saved["go"]) else "FAIL", why=json.dumps(row, ensure_ascii=False))
                alive, before = True, after
        finally:
            tui.close()


def isolate(ntl):
    """Hủy một lượt thật trong khi phiên kia đang chờ. Câu trả lời muộn phải bị từ chối, phiên kia không được lẫn."""
    lives = [Live(ntl, mode) for mode in ("auto", "think")]
    links = [live.relay(proof=False) for live in lives]
    if not all(links):
        raise Stop("cần cả hai đoạn chat Auto và Think đang mở thẻ, chưa gửi gì")
    tags = [secrets.token_hex(4) for _ in lives]
    tuis = [Tui(live, "--trial", live.mode, session=link["session"]) for live, link in zip(lives, links)]
    try:
        for tui, tag in zip(tuis, tags):
            tui.type(f"Không cần đọc mã. Viết một đoạn khoảng 150 từ về kiểm thử phần mềm, dòng cuối là đúng chuỗi {tag}")

        def state(i):
            """Trạng thái của lượt vừa gõ, không phải lượt đã xong trước đó."""
            turn = tuis[i].link()["last_turn"]
            return "NONE" if turn["id"] == (links[i]["last_turn"] or {}).get("id") else turn["state"]

        def until(check, seconds):
            end = time.time() + seconds
            while time.time() < end and not check():
                for tui in tuis:
                    tui.term.pump(0.3)
            return check()
        if not until(lambda: state(0) in ("SENT", "STARTED"), 60):
            raise Stop(f"lượt Auto ở {state(0)}, chưa hủy được")
        for _ in range(2):
            tuis[0].term.keys("\x1b", 0.4)
        local = until(lambda: state(0) == "CANCELLED", 15)
        remote = tuis[0].link()["remote"]
        print("Auto: LOCAL_CANCELLED" if local else f"Auto: {state(0)}", remote, flush=True)
        other = until(lambda: state(1) == "ANSWERED", 300)
        tuis[1].term.pump(2)
        # ChatGPT vẫn viết xong và nộp muộn: bị từ chối, và cho biết đoạn chat đã rảnh.
        freed = until(lambda: tuis[0].link()["remote"] is None, 120)
        mine, theirs = flat(tuis[0].term.screen()), flat(tuis[1].term.screen())
        good = local and remote == "REMOTE_CANCEL_UNKNOWN" and other and theirs.count(tags[1]) >= 2 and mine.count(tags[0]) == 1 and tags[1] not in mine and tags[0] not in theirs
        detail = {"remote_after_cancel": remote, "late_reply_refused": freed, "other_session_answered": other}
        lives[0].save("L6", "PASS" if good else "FAIL", why="" if good else "hủy hoặc cách ly không đúng", **detail)
        lives[1].save("L6", "PASS" if good else "FAIL", why="", **detail)
    finally:
        for tui in tuis:
            tui.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--mode", choices=["auto", "think"], default="auto")
    parser.add_argument("--session", help="phiên cần dùng khi repo mồi có nhiều phiên đang mở thẻ")
    parser.add_argument("--ntl", default=shutil.which("ntl"), help="binary ntl cần thử")
    parser.add_argument("command", choices=["preflight", "run", "normal", "isolate", "go", "status", "stop"])
    args = parser.parse_args()
    if not args.ntl:
        parser.error("không thấy ntl trong PATH, dùng --ntl")
    live = Live(str(pathlib.Path(args.ntl).resolve()), args.mode, args.session)
    try:
        if args.command == "preflight":
            raise SystemExit(0 if live.preflight() else 6)
        if args.command == "status":
            for mode in ("auto", "think"):
                cases = Live(live.ntl, mode).saved["cases"]
                print(mode, " ".join(f"{c}={cases.get(c, {}).get('result', 'NOT_RUN')}" for c in CASES))
        elif args.command == "go":
            resume(live.ntl)
        elif args.command == "isolate":
            isolate(live.ntl)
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
