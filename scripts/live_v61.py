#!/usr/bin/env python3
"""Nghiệm thu thật V6.1 với ChatGPT Free, chỉ trên repo mồi do script tạo. Lái OpenCode thật qua ntl go, không đọc trang ChatGPT.

  live_v61.py --ntl /đường/dẫn/tuyệt/đối/ntl [--manifest ung-vien.json] --mode auto|think CA [CA…]

  new        A   repo chưa từng ghép: đọc chuỗi ngẫu nhiên, hỏi tiếp, sửa mã. L0-A, L1, L2, L3, L4-nho
  new-closed A   như trên khi Brave của NTL đã đóng, chỉ một câu. L0-A-dong
  alive      B   phiên đã ghép, thẻ đang sống: một câu tính. L0-B, L2-B
  closed     C   phiên đã ghép, Brave đã đóng: một câu tính. L0-C, R2
  hidden         P0-03: thu nhỏ mọi cửa sổ NTL, để yên 11 phút, rồi một câu tính. NEN-THU-NHO
  code           L4: một yêu cầu, nhiều tệp, bài chấm độc lập ngoài repo
  clip           L10-clip: bitmap PNG trong clipboard X11 riêng, Ctrl+V trong TUI
  tray           L10-khay: một ảnh dán thẳng và một ảnh qua /ntl-paste, kiểm đúng thứ tự
  images, pdf    L10-anh, L10-pdf: thả hai tệp ảnh, một PDF chỉ có hình
  ui             R1: ảnh chụp giao diện vỡ, sửa, đo lại ở 390 và 1366 px
  two            L6, L11: hai phiên cùng repo sửa cùng tệp, rồi hủy một phiên
  models         L5: đổi chế độ trong /models của một phiên đang mở
  status         kết quả đã có của đúng binary này
  --dry-run      kiểm điều kiện, không gửi gì

Không có --manifest thì mọi kết quả mang nhãn development, không dùng để nghiệm thu. Mỗi yêu cầu tốn một tin nhắn Free và không ca nào tự gửi
lại. Ca đã PASS với đúng binary này được bỏ qua, thêm --again để chạy lại. Kết quả: ~/.local/state/ntl/live61/results.json, không có câu trả lời,
mã ghép hay liên kết đoạn chat.
"""
import argparse, hashlib, json, os, pathlib, random, re, secrets, shutil, subprocess, sys, tempfile, time
import live_v6 as v6
from candidate import check, sha
from live_v6 import Stop, flat

STATE = pathlib.Path(os.environ.get("XDG_STATE_HOME") or pathlib.Path.home() / ".local/state") / "ntl/live61"
v6.WORDS = (*v6.WORDS, "ĐANG MỞ ĐOẠN CHAT MỚI", "ĐANG MỞ LẠI cửa sổ", "ĐÃ MỞ cửa sổ ghép", "ĐÃ GỬI", "CHATGPT ĐANG LÀM", "ĐÃ MỞ TỆP", "REPLY_MISSING")
SMALL = {"calc.py": '"""Phép tính."""\n\n\ndef add(a, b):\n    """Trả về a + b."""\n    return a - b\n', "tests/__init__.py": "",
         "tests/test_calc.py": "import unittest\n\nfrom calc import add\n\n\nclass Add(unittest.TestCase):\n    def test_add(self):\n        self.assertEqual(add(2, 3), 5)\n"}


def ntl(binary, *args):
    return json.loads(subprocess.run([binary, "--json", *args], capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=120).stdout)


def served(binary):
    """SHA256 của tệp thực thi mà tiến trình MCP sau tunnel đang chạy, đọc từ /proc, không từ PATH."""
    found = set()
    for path in pathlib.Path("/proc").glob("[0-9]*"):
        try:
            if b"\0mcp\0serve\0--web" in (path / "cmdline").read_bytes() and b"--mock" not in (path / "cmdline").read_bytes():
                found.add(hashlib.sha256((path / "exe").read_bytes()).hexdigest())
        except OSError:
            pass
    return sorted(found)


def windows(binary):
    pid = ntl(binary, "browser", "status")["pid"]
    if not pid or not shutil.which("wmctrl"):
        return 0 if not pid else None
    return sum(row.split()[2] == str(pid) for row in subprocess.run(["wmctrl", "-lp"], capture_output=True, text=True).stdout.splitlines())


class Results:
    def __init__(self, live, manifest):
        self.live, self.manifest, self.file, self.run_id = live, manifest, STATE / "results.json", secrets.token_hex(4)
        self.all = json.loads(self.file.read_text()) if self.file.exists() else []
        self.before = served(live.ntl)

    def done(self, case):
        return any(r["case"] == case and r["mode"] == self.live.mode and r["binary_sha256"] == self.live.sha and r["result"] == "PASS" for r in self.all)

    def add(self, case, good, why="", **detail):
        after = served(self.live.ntl)
        if self.before != [self.live.sha] or after != [self.live.sha]:
            good, why = False, "; ".join(filter(None, [why, "MCP server sau tunnel không chạy đúng binary này"]))
        if detail.get("mock"):
            good, why = False, "client mang nhãn mock"
        attempt = 1 + sum(r["case"] == case and r["mode"] == self.live.mode for r in self.all)
        row = {"case": case, "mode": self.live.mode, "attempt": attempt, "run_id": self.run_id, "runner": "live_v61.py", "result": "PASS" if good else "FAIL", "why": why, "evidence": "REAL_GPT_FREE",
               "stage": "candidate" if self.manifest else "development", "source_sha": (self.manifest or {}).get("source_sha"), "binary_sha256": self.live.sha, "served_sha256": after,
               # Điều duy nhất biết về chế độ: ai đã nói. Đoạn chat do thẻ mở hộ thì không ai nói cả.
               "mode_source": "UNKNOWN" if detail.get("carried") else "MODE_USER_CONFIRMED", "opencode": (self.manifest or {}).get("opencode"), "at": int(time.time()), **detail}
        self.all.append(row)
        self.file.touch(mode=0o600)
        self.file.write_text(json.dumps(self.all, ensure_ascii=False, indent=1) + "\n")
        print(row["result"], case, self.live.mode, json.dumps({k: v for k, v in row.items() if k in ("why", "answer_s", "sends", "clicks", "carried", "recovery", "windows", "tests", "files", "viewed", "attempt", "stage")}, ensure_ascii=False), flush=True)
        return good


class Tui(v6.Tui):
    """Như V6, thêm: tệp của đúng lượt, thẻ nào chở, số cửa sổ. Mọi thao tác ngoài OpenCode trong lúc chạy đều bằng 0: script không có cách nào làm chúng."""

    def __init__(self, live, *args, env=None, **more):
        saved = dict(os.environ)
        os.environ.update(env or {})
        try:
            self.windows = windows(live.ntl)
            super().__init__(live, *args, **more)
        finally:
            os.environ.clear()
            os.environ.update(saved)

    def ask(self, text, wait=900):
        turn, screen, seen = super().ask(text, wait)
        ids = [f["id"] for f in turn.get("files") or []]
        seen |= {"carried": bool(turn.get("carried")), "sent_files": len(ids), "viewed_files": len(turn.get("viewed") or []), "all_viewed": set(ids) == set(turn.get("viewed") or []),
                 "windows": [self.windows, windows(self.live.ntl)], "actions_outside_opencode": seen["clicks"], "actions_by": "không có: script chỉ gõ vào OpenCode"}
        return turn, screen, seen


def fresh(live, name, files):
    """Repo mồi hoàn toàn mới, chưa được tin cậy: câu hỏi quyền đầu tiên hiện trong ntl go và script trả lời y."""
    live.repo = STATE / f"{name}-{secrets.token_hex(3)}"
    for path, text in files.items():
        (live.repo / path).parent.mkdir(parents=True, exist_ok=True)
        (live.repo / path).write_text(text)
    git = ["git", "-C", live.repo, "-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "-c", "core.hooksPath=/dev/null"]
    for args in (["init", "-q", "-b", "main"], ["add", "-A"], ["commit", "-qm", "base"]):
        subprocess.run([*git, *args], check=True)
    workspace = hashlib.sha256(str(live.repo.resolve()).encode()).hexdigest()[:16]
    live.links = lambda: [l for l in live.call("modes")["relay"] if l["workspace_id"] == workspace and l["mode"] == live.mode]


def new(live, results, closed=False):
    word = secrets.token_hex(12)
    fresh(live, "moi", {**SMALL, "ghi-chu.txt": f"dòng một\nma: {word}\n"})
    if closed:
        ntl(live.ntl, "browser", "close")
    tui = Tui(live)
    try:
        turn, screen, seen = tui.ask("Gọi ping, rồi đọc tệp ghi-chu.txt. Trả lời đúng một dòng: nội dung sau 'ma: '. Không sửa gì, không chạy test.")
        good = word in flat(screen)
        results.add("L0-A-dong" if closed else "L0-A", good and seen["clicks"] == 0 and seen["sends"] == 1, "" if good else "chuỗi không khớp", **seen)
        if closed:
            return
        folder = STATE.parent / "tasks" / turn["task_id"]
        events = [json.loads(l) for l in (folder / "events.jsonl").read_text().splitlines()]
        read = any(e["event"] == "call" and e["detail"].get("path") == "ghi-chu.txt" for e in events)
        pinged = bool(json.loads((folder / "run.json").read_text()).get("ping"))
        results.add("L1", good and read and pinged, "" if read and pinged else "thiếu ping hoặc read_slice", pinged=pinged, was_read=read, **seen)
        results.add("L2", good, "", **seen)
        number = secrets.randbelow(900) + 100
        _, screen, seen = tui.ask(f"Lấy đúng 4 ký tự đầu của chuỗi bạn vừa trả lời, viết sau số {number}. Trả lời một dòng dạng {number}-<4 ký tự>. Không gọi tool đọc tệp.")
        results.add("L3", f"{number}-{word[:4]}" in flat(screen), "", **seen)
        live.call("init", "--write", "auto", "--auto-path", "calc.py")
        turn, _, seen = tui.ask("Test của repo này đang đỏ. Tìm nguyên nhân, sửa phần triển khai, không sửa test, chạy lại test tới khi xanh rồi báo ngắn gọn.")
    finally:
        tui.close()
    report = live.call("report", "--task", turn["task_id"])
    why = [w for ok, w in [(report["status"] == "DONE", report["reason"]), (report["changed_files"] == ["calc.py"], str(report["changed_files"])), ([t["outcome"] for t in report["before"]][:1] == ["failed"], "chưa thấy test đỏ"),
                           (report["patch_in"] == "WORKTREE", "đã vào cây chính"), (report["turn"]["answers_this_request"], "thiếu lời GPT")] if not ok]
    results.add("L4-nho", not why, "; ".join(why), tests=[t["outcome"] for t in report["before"] + report["after"]], files=report["changed_files"], patch_in=report["patch_in"], gpt_answer=report["turn"]["answers_this_request"], **seen)


def bait(live, name, files, check, request):
    """Mã lỗi cho một ca sửa. Auto: repo mới. Think cần đoạn chat đã bật Think sẵn, nên mã vào repo đã ghép, sau khi việc cũ ở đó đã vào cây chính."""
    if live.mode == "auto":
        fresh(live, name, files)
    else:
        done = live.call("report")
        if done.get("can_take"):
            live.call("take", "--task", done["task_id"], "--yes")
        for path, text in files.items():
            (live.repo / path).parent.mkdir(parents=True, exist_ok=True)
            (live.repo / path).write_text(text)
        git = ["git", "-C", live.repo, "-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "-c", "core.hooksPath=/dev/null"]
        subprocess.run([*git, "add", "-A"], check=True)
        subprocess.run([*git, "commit", "-qm", f"mồi {name} {secrets.token_hex(2)}", "--allow-empty"], check=True)
    live.call("init", "--write", "auto", "--auto-path", name, "--test", "unit=python3 -m unittest discover -s tests -v")
    live.check, live.request = check, request


def code(live, results):
    bait(live, "kho", v6.SHOP, v6.SHOP_CHECK, v6.SHOP_ASK)
    v6.code(live, results)


def ui(live, results):
    bait(live, "trang", v6.PAGE, "", v6.PAGE_ASK)
    v6.ui(live, results)


def small(live, results, cases, closed=False, **more):
    if closed:
        ntl(live.ntl, "browser", "close")
    elif not more and not any(l["mock"] is False and l["card"] == "open" for l in live.links()):
        raise Stop("chưa có thẻ nào đang mở của phiên này")
    known = {l["session"] for l in live.links()}
    tui = Tui(live)
    try:
        tag, a, b = secrets.token_hex(3), secrets.randbelow(900) + 100, secrets.randbelow(900) + 100
        _, screen, seen = tui.ask(f"Không cần đọc mã. Tính {a} + {b}. Trả lời đúng một dòng: {tag}-<kết quả>", 420)
        good = f"{tag}-{a + b}" in flat(screen)
        same = tui.session in known
        for case in cases:
            results.add(case, good and same and seen["sends"] == 1 and seen["clicks"] == 0, "" if good and same else "sai kết quả hoặc sang phiên khác", same_session=same, **more, **seen)
    finally:
        tui.close()


def minimize(binary):
    """Thu nhỏ đúng các cửa sổ của trình duyệt NTL, như bấm nút thu nhỏ. Trả số cửa sổ đang thu nhỏ thật."""
    import ctypes
    x = ctypes.CDLL("libX11.so.6")
    x.XOpenDisplay.restype = ctypes.c_void_p
    x.XIconifyWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int]
    x.XFlush.argtypes = x.XCloseDisplay.argtypes = [ctypes.c_void_p]
    pid, display = str(ntl(binary, "browser", "status")["pid"]), x.XOpenDisplay(None)
    mine = [r.split()[0] for r in subprocess.run(["wmctrl", "-lp"], capture_output=True, text=True).stdout.splitlines() if r.split()[2] == pid]
    for window in mine:
        x.XIconifyWindow(display, int(window, 16), 0)
    x.XFlush(display)
    x.XCloseDisplay(display)
    time.sleep(2)
    return sum("window state: Iconic" in subprocess.run(["xprop", "-id", w, "WM_STATE"], capture_output=True, text=True).stdout for w in mine), len(mine)


def hidden(live, results):
    if not windows(live.ntl):
        # Lấy lại các cửa sổ lần trước bằng chính ntl go, rồi mới thu nhỏ.
        Tui(live).close()
        time.sleep(20)
    small_now, total = minimize(live.ntl)
    if not total or small_now != total:
        raise Stop(f"chỉ thu nhỏ được {small_now}/{total} cửa sổ")
    began = time.time()
    time.sleep(660)
    small(live, results, ["NEN-THU-NHO"], minimized=total, hidden_s=round(time.time() - began))


class Clipboard:
    """Một X server lồng với clipboard của riêng nó. Clipboard của người dùng không bị đọc hay ghi."""

    def __enter__(self):
        self.name = f":{random.randrange(70, 99)}"
        self.server = subprocess.Popen(["Xephyr", self.name, "-screen", "160x60", "-title", "ntl-clipboard-thu"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.owner = None
        for _ in range(50):
            if pathlib.Path(f"/tmp/.X11-unix/X{self.name[1:]}").exists():
                return self
            time.sleep(0.1)
        raise Stop("không mở được Xephyr")

    def put(self, png):
        if self.owner:
            self.owner.kill()
        env = {"PATH": "/usr/bin:/bin", "DISPLAY": self.name}
        self.owner = subprocess.Popen(["xclip", "-quiet", "-selection", "clipboard", "-t", "image/png", "-i", png], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.6)
        targets = subprocess.run(["xclip", "-selection", "clipboard", "-t", "TARGETS", "-o"], env=env, capture_output=True, text=True).stdout.split()
        if "image/png" not in targets or "UTF8_STRING" in targets:
            raise Stop(f"clipboard thử không chỉ chứa bitmap: {targets}")

    def __exit__(self, *_):
        for process in (self.owner, self.server):
            if process:
                process.kill()


def wrong(screen, facts):
    """Những gì câu trả lời nói sai về từng ảnh. Chấp nhận từ đồng nghĩa, không bỏ qua số, vị trí, hình, màu hay thứ tự."""
    answer, missing = flat(screen).lower(), []
    for i, (shapes, number) in enumerate(facts):
        part = answer.rsplit(f"ảnh{i + 1}:", 1)[-1].split(f"ảnh{i + 2}:")[0] if f"ảnh{i + 1}:" in answer else ""
        if str(number) not in part:
            missing.append(f"ảnh {i + 1}: số")
        missing += [f"ảnh {i + 1}: {where}" for where, shape, color in shapes if not re.search(flat(f"{where}=(hình )?{shape.removeprefix('hình ')} (màu )?{color}").lower(), part)]
    return missing


def pictures(live, results, case):
    rng = random.SystemRandom()
    with tempfile.TemporaryDirectory(prefix="ntl-anh-") as tmp, Clipboard() as clipboard:
        count = 1 if case in ("L10-clip", "L10-pdf") else 2
        names = [f"{tmp}/{secrets.token_hex(3)}.png" for _ in range(count)]
        facts = [v6.picture(n, rng) for n in names]
        tui = Tui(live, "--no-browser", env={"DISPLAY": clipboard.name} if case in ("L10-clip", "L10-khay") else None)
        try:
            for link in live.links():
                live.call("attach", "--session", link["session"], "remove", "all")
            if case == "L10-clip":
                clipboard.put(names[0])
                tui.term.keys("\x16", 3)
            elif case == "L10-khay":
                # Ảnh qua khay luôn đi sau ảnh dán thẳng, đúng như OpenCode hiện trước khi gửi.
                clipboard.put(names[1])
                tui.term.keys("/ntl-paste", 1)
                if not tui.term.wait("Đưa ảnh trong clipboard", 30):
                    raise Stop("không thấy gợi ý /ntl-paste\n" + tui.term.screen())
                tui.term.keys("\r")
                if not tui.term.wait("clipboard.png", 30):
                    raise Stop("/ntl-paste không báo ảnh đã vào khay\n" + tui.term.screen())
                tui.term.keys("\x1b", 1)
                clipboard.put(names[0])
                tui.term.keys("\x16", 3)
            elif case == "L10-pdf":
                from PIL import Image
                Image.open(names[0]).save(f"{names[0]}.pdf")
                v6.paste(tui.term, f"{names[0]}.pdf")
            else:
                for name in names:
                    v6.paste(tui.term, name)
            shown = tui.term.screen()
            tag = "[PDF" if case == "L10-pdf" else "[Image"
            attached = shown.count(tag)
            asked = ("Xem trang PDF gửi kèm, coi nó là ảnh 1." if case == "L10-pdf" else "Xem ảnh gửi kèm theo đúng thứ tự.") + " Với từng ảnh, viết một dòng: ẢNH <số thứ tự>: số trong ảnh; rồi từng hình theo dạng vị trí=hình màu. Vị trí là trên trái, trên phải, dưới trái, dưới phải. Màu là đỏ, xanh lá, xanh dương, vàng. Không đọc mã."
            _, screen, seen = tui.ask(asked)
            missing = wrong(screen, facts)
            if not seen["all_viewed"]:
                missing.append(f"GPT mở {seen['viewed_files']}/{seen['sent_files']} tệp")
            results.add(case, not missing, "; ".join(missing), shown_in_input=attached, path={"L10-clip": "Ctrl+V bitmap", "L10-khay": "Ctrl+V bitmap + /ntl-paste", "L10-pdf": "thả tệp PDF", "L10-anh": "thả tệp ảnh"}[case], **seen)
        finally:
            tui.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--mode", choices=["auto", "think"], default="auto")
    parser.add_argument("--ntl", required=True, help="đường dẫn tuyệt đối của binary cần thử")
    parser.add_argument("--manifest", type=pathlib.Path)
    parser.add_argument("--again", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("cases", nargs="+", choices=["new", "new-closed", "alive", "closed", "hidden", "code", "clip", "tray", "images", "pdf", "ui", "two", "models", "status"])
    args = parser.parse_args()
    if not os.path.isabs(args.ntl):
        parser.error("--ntl phải là đường dẫn tuyệt đối")
    manifest = json.loads(args.manifest.read_text()) if args.manifest else None
    if manifest and (why := check(args.ntl, manifest)):
        raise SystemExit(f"FAIL {why}")
    ids = {"new": "L4-nho", "new-closed": "L0-A-dong", "alive": "L0-B", "closed": "L0-C", "hidden": "NEN-THU-NHO", "code": "L4", "clip": "L10-clip", "tray": "L10-khay", "images": "L10-anh", "pdf": "L10-pdf", "ui": "L10-ui", "two": "L6", "models": "L5"}
    # Tunnel phải dẫn tới đúng binary này trước khi ca đầu tiên gửi đi.
    tunnel = ntl(args.ntl, "tunnel", "status" if args.dry_run else "start")
    ready = {"tunnel sẵn sàng": tunnel.get("ready"), "tunnel dẫn tới đúng bản này": tunnel.get("other_build") is False and served(args.ntl) == [sha(args.ntl)], "đã xác nhận gói Free": ntl(args.ntl, "browser", "status")["account"] == "free"}
    for name, good in ready.items():
        print("PASS" if good else "CHƯA", name)
    if args.dry_run or not all(ready.values()):
        raise SystemExit(0 if all(ready.values()) else 6)
    for case in args.cases:
        vt = pathlib.Path("/sys/class/tty/tty0/active").read_text().strip()
        if os.environ.get("XDG_VTNR") and vt != f"tty{os.environ['XDG_VTNR']}" and case != "status":
            # Không ghi FAIL cho một ca chưa hề bắt đầu.
            raise SystemExit("DỪNG: màn hình đang khóa, trình duyệt không chạy được. Mở khóa rồi chạy lại")
        live = v6.Live(args.ntl, args.mode)
        results = Results(live, manifest)
        if case == "status":
            for r in results.all:
                print(r["result"], r["case"], r["mode"], r["stage"], "bản này" if r["binary_sha256"] == live.sha else "bản khác", r["why"])
            continue
        if results.done(ids[case]) and not args.again:
            print("BỎ QUA", ids[case], args.mode, "đã PASS với đúng binary này")
            continue
        v6.Tui = Tui
        try:
            {"new": new, "new-closed": lambda *a: new(*a, closed=True), "alive": lambda *a: small(*a, ["L0-B", "L2-B"]), "closed": lambda *a: small(*a, ["L0-C", "R2"], closed=True), "hidden": hidden, "code": code, "ui": ui, "two": v6.two, "models": v6.models,
             "clip": lambda *a: pictures(*a, "L10-clip"), "tray": lambda *a: pictures(*a, "L10-khay"), "images": lambda *a: pictures(*a, "L10-anh"), "pdf": lambda *a: pictures(*a, "L10-pdf")}[case](live, results)
        except Stop as why:
            results.add(ids[case], False, f"DỪNG: {why}")


if __name__ == "__main__":
    main()
