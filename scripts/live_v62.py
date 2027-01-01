#!/usr/bin/env python3
"""Nghiệm thu thật V6.2 với ChatGPT Free, chỉ trên repo mồi do script tạo. Lái OpenCode thật qua ntl go, không đọc trang ChatGPT.

  live_v62.py --ntl /đường/dẫn/tuyệt/đối/ntl [--manifest ung-vien.json] [--mode auto|think] CA [CA…]

  modes        L5-positive: Auto → Think → Auto trong một TUI của ntl go, một phiên. Mỗi câu đọc một tệp ngẫu nhiên khác nhau
  new          L0-A, L1, L2, L3, L4-nho: repo mới. Chỉ Auto
  ask          L1, L2, L3 trong phiên đã ghép
  alive        L0-B    closed    L0-C, R2: Brave của NTL đã đóng
  overlap      L11-overlap, L4 cho cả hai chế độ: hai repo, hai cửa sổ, hai lượt thật chồng nhau
  two          L11-conflict, L6: hai phiên cùng repo sửa cùng tệp, rồi hủy một phiên
  ui           R1: ảnh chụp giao diện vỡ, sửa, test, đo lại ở 390 và 1366 px
  images pdf tray      L10: hai ảnh theo thứ tự, PDF chỉ có hình, dán thẳng cộng khay
  xfce vscode  L10: Ctrl+V một bitmap trong cửa sổ terminal thật
  cut          R3: đóng OpenCode khi ChatGPT đang làm, mở lại, đọc đúng câu trả lời đã lưu, không gửi lại
  tunnel       L9: giết tunnel-client rồi hỏi. ntl phải tự nối lại và gửi một lần
  hidden       L8: thu nhỏ mọi cửa sổ NTL 11 phút rồi hỏi ở cả hai chế độ
  status       kết quả đã có     --dry-run   chỉ kiểm điều kiện, không gửi gì

Mỗi yêu cầu tốn một tin nhắn Free. Không ca nào tự gửi lại. Một ca được bỏ qua chỉ khi đã PASS với đúng ứng viên, đúng bài thử này và đúng
chế độ. Không có --manifest thì mọi kết quả là DEV. Kết quả: ~/.local/state/ntl/live62/results.json, không có câu trả lời, mã ghép hay liên kết.
"""
import argparse, fcntl, hashlib, json, os, pathlib, secrets, subprocess, sys, tempfile, threading, time
import live_v6 as v6
import live_v61 as v61
import terminal as terminal_module
from candidate import check, parts, sha
from live_v6 import Stop, flat

PROTOCOL = 1
STATE = v61.STATE.with_name("live62")
v61.STATE = STATE
ANY = ("auto", "think")
GIT = ["-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "-c", "core.hooksPath=/dev/null"]


def short(text):
    return hashlib.sha256(text.encode()).hexdigest()[:10]


class Results(v61.Results):
    """Mỗi dòng nói rõ nó của ứng viên nào, bài thử nào và điều gì không quan sát được."""

    def __init__(self, live, manifest):
        self.live, self.manifest, self.file, self.run_id = live, manifest, STATE / "results.json", secrets.token_hex(4)
        self.all = json.loads(self.file.read_text()) if self.file.exists() else []
        self.before, self.test = v61.served(live.ntl), parts()["live_tests"]

    def key(self, case, mode):
        return [case, mode, PROTOCOL, self.live.sha, self.test, "CANDIDATE" if self.manifest else "DEV"]

    def done(self, case, mode=None):
        return any(r["key"] == self.key(case, mode or self.live.mode) and r["result"] == "PASS" for r in self.all)

    def add(self, case, good, why="", mode=None, turns=(), **detail):
        mode, after = mode or self.live.mode, v61.served(self.live.ntl)
        if self.before != [self.live.sha] or after != [self.live.sha]:
            good, why = False, "; ".join(filter(None, [why, "MCP server sau tunnel không chạy đúng binary này"]))
        if detail.get("mock"):
            good, why = False, "client mang nhãn mock"
        row = {"schema": 2, "case": case, "mode": mode, "key": self.key(case, mode), "run_id": self.run_id, "attempt_id": secrets.token_hex(4),
               "attempt": 1 + sum(r["case"] == case and r["mode"] == mode for r in self.all), "result": "PASS" if good else "FAIL", "why": why, "evidence": "WEB_REAL",
               "stage": "CANDIDATE" if self.manifest else "DEV", "source_sha": (self.manifest or {}).get("source_sha"), "binary_sha256": self.live.sha, "served_sha256": after, "at": int(time.time()),
               # Script chỉ gõ vào OpenCode. Việc người dùng làm ở cửa sổ khác trong lúc đó không được quan sát.
               "script_actions_outside_opencode": 0, "user_actions_outside_opencode": "UNKNOWN", "events": [event(t, mode) for t in turns], **detail}
        self.all.append(row)
        self.file.touch(mode=0o600)
        self.file.write_text(json.dumps(self.all, ensure_ascii=False, indent=1) + "\n")
        print(row["result"], case, mode, json.dumps({k: v for k, v in row.items() if k in ("why", "answer_s", "sends", "clicks", "carried", "recovery", "windows", "tests", "files", "overlap_s", "facts", "app")}, ensure_ascii=False), flush=True)
        return good


def event(turn, mode):
    """Một lượt, đủ để đối chiếu mà không nhận ra ai: mã băm, từng trạng thái và lúc bắt đầu."""
    return {"turn": short(turn["id"]), "task": short(turn["task_id"]), "mode": turn.get("mode", mode), "trail": turn["trail"], "carried": bool(turn.get("carried")),
            "files": [f["id"] for f in turn.get("files") or []], "viewed": turn.get("viewed") or []}


def span(turn):
    """Từ lúc đoạn chat nhận tin tới khi có câu trả lời, mili giây. Không tính lúc chờ ở máy này."""
    begin = next(at for state, at in turn["trail"] if state in ("SENT", "STARTED"))
    return begin, turn["trail"][-1][1]


def facts(live, session, mode):
    report = live.call("modes")
    return next((l["mode_facts"] for l in report["relay"] if l["session"] == session and l["mode"] == mode), None)


class Tui(v61.Tui):
    """Thêm: mọi lượt của lần mở này, để ghi vào sổ."""

    def ask(self, text, wait=900):
        turn, screen, seen = super().ask(text, wait)
        seen["facts"] = facts(self.live, self.session, self.live.mode)
        seen["turns"] = [turn]
        return turn, screen, seen


def commit(repo, files, message):
    for path, text in files.items():
        (repo / path).parent.mkdir(parents=True, exist_ok=True)
        (repo / path).write_text(text)
    subprocess.run(["git", "-C", repo, *GIT, "add", "--", *files], check=True)
    subprocess.run(["git", "-C", repo, *GIT, "commit", "-qm", message], check=True)


def settle(live):
    """Việc cũ của repo mồi, ở cả hai chế độ, vào cây chính rồi commit, để lượt sau bắt đầu từ đó. Còn sót thì dừng, không gửi gì."""
    last = live.call("report")
    for task in [last.get("task_id"), *(b["task_id"] for b in last.get("beside", []))]:
        done = live.call("report", "--task", task) if task else {}
        if done.get("changed_files") and done["patch_in"] == "WORKTREE":
            took = live.call("take", "--task", task, "--yes", "--prefer")
            if not took.get("taken"):
                raise Stop(f"việc cũ của repo mồi chưa vào được cây chính: {took.get('error')}")
            subprocess.run(["git", "-C", live.repo, *GIT, "commit", "-qam", "bản vá của lượt trước"])


def modes(live, results):
    """Phiên Think đã ghép. Auto của chính phiên đó chưa có đoạn chat, nên thẻ Auto của phiên khác mở hộ một đoạn chat mới."""
    think = v6.Live(live.ntl, "think")
    used = json.loads((STATE.parent / "go.json").read_text())
    workspace = hashlib.sha256(str(think.repo.resolve()).encode()).hexdigest()[:16]
    session = used.get(workspace, {}).get("think", {}).get("session")
    if not session:
        raise Stop("chưa có phiên Think nào đã ghép trong repo mồi")
    every = lambda: [l for l in think.call("modes")["relay"] if l["session"] == session]
    settle(think)
    words, names = [secrets.token_hex(12) for _ in range(3)], [f"muc-{secrets.token_hex(3)}.txt" for _ in range(3)]
    commit(think.repo, {n: f"dòng một\nma: {w}\n" for n, w in zip(names, words)}, "ba tệp ngẫu nhiên")
    order, title = ("auto", "think", "auto"), lambda m: f"GPT Web Free {m.capitalize()}"
    # Lượt Auto đầu đi vào phiên Think sẵn có; go auto --session cần một liên kết Auto đã ghép, nên mở bằng go think rồi chọn Auto.
    think.links = every
    before = v61.windows(live.ntl)
    tui = v6.Tui(think, "--session", session, command=["go", "think"])
    tui.session, turns, why = session, [], []

    def choose(mode):
        tui.term.keys("\x1b", 0.6)
        for char in "/models":
            tui.term.keys(char, 0.03)
        tui.term.pump(0.8)
        tui.term.keys("\r", 1.2)
        both = all(title(m) in tui.term.screen() for m in ANY)
        for char in title(mode):
            tui.term.keys(char, 0.02)
        tui.term.pump(0.8)
        tui.term.keys("\r", 1.5)
        return both
    try:
        for n, mode in enumerate(order):
            if not choose(mode):
                why.append(f"lượt {n + 1}: /models không có đủ hai chế độ")
            turn, screen, seen = tui.ask(f"Gọi ping, rồi đọc tệp {names[n]}. Trả lời đúng một dòng: nội dung sau 'ma: '. Không sửa gì, không chạy test.", 900)
            link = next(l for l in every() if (l["last_turn"] or {}).get("id") == turn["id"])
            turns.append({**turn, "mode": link["mode"]})
            shown = flat(screen)
            good = [(link["mode"] == mode, f"đi tới {link['mode']}"), (words[n] in shown, "không thấy đúng chuỗi"), (seen["sends"] == 1, f"gửi {seen['sends']} lần"), (seen["clicks"] == 0, "phải bấm")]
            why += [f"lượt {n + 1} {mode}: {w}" for ok, w in good if not ok]
    finally:
        tui.close()
    if turns[0]["task_id"] != turns[-1]["task_id"] or turns[0]["task_id"] == turns[1]["task_id"]:
        why.append("task không tách theo chế độ")
    results.add("L5-positive", not why, "; ".join(why), turns=turns, same_tui=True, windows=[before, v61.windows(live.ntl)], facts={m: facts(think, session, m) for m in ANY}, sends=[1] * 3 if not why else None, mock=False, mode="auto+think")


def ask(live, results):
    settle(live)
    name, word = f"so-{secrets.token_hex(3)}.txt", secrets.token_hex(12)
    commit(live.repo, {name: f"dòng một\nma: {word}\n"}, "tệp ngẫu nhiên")
    tui = Tui(live)
    try:
        turn, screen, seen = tui.ask(f"Gọi ping, rồi đọc tệp {name}. Trả lời đúng một dòng: nội dung sau 'ma: '. Không sửa gì, không chạy test.")
        folder = STATE.parent / "tasks" / turn["task_id"]
        read = any(e["event"] == "call" and e["detail"].get("path") == name for e in map(json.loads, (folder / "events.jsonl").read_text().splitlines()))
        pinged, good = bool(json.loads((folder / "run.json").read_text()).get("ping")), word in flat(screen)
        results.add("L1", good and read and pinged, "" if good and read and pinged else str([good, read, pinged]), **seen)
        results.add("L2", good and seen["sends"] == 1 and seen["clicks"] == 0, "", **seen)
        number = secrets.randbelow(900) + 100
        _, screen, seen = tui.ask(f"Lấy đúng 4 ký tự đầu của chuỗi bạn vừa trả lời, viết sau số {number}. Trả lời một dòng dạng {number}-<4 ký tự>. Không gọi tool đọc tệp.")
        results.add("L3", f"{number}-{word[:4]}" in flat(screen), "", **seen)
    finally:
        tui.close()


def overlap(live, results):
    """Auto và Think, hai repo, hai terminal. Chồng nhau nghĩa là hai khoảng từ SENT tới trả lời giao nhau, không phải hai cửa sổ cùng mở."""
    lives, out, errors = {m: v6.Live(live.ntl, m) for m in ANY}, {}, []
    settle(lives["think"])
    kits = {"auto": ("kho", v6.SHOP, v6.SHOP_CHECK, v6.SHOP_ASK), "think": ("lich", v6.TIME, v6.TIME_CHECK, v6.TIME_ASK)}
    for mode, one in lives.items():
        v61.bait(one, *kits[mode])
    sheets = {m: Results(lives[m], results.manifest) for m in ANY}
    lock = threading.Lock()

    def run(mode):
        sheet, kept = sheets[mode], []
        # Hai sổ cùng một tệp: gom lại rồi ghi lần lượt.
        sheet.add = lambda case, good, why="", **d: kept.append((case, good, why, d))
        try:
            v6.code(lives[mode], sheet)
        except Stop as stop:
            with lock:
                errors.append(f"{mode}: {stop}")
        out[mode] = kept
    threads = [threading.Thread(target=run, args=(m,)) for m in ANY]
    for thread in threads:
        thread.start()
        time.sleep(1)
    for thread in threads:
        thread.join()
    turns = {}
    for mode in ANY:
        for case, good, why, detail in out.get(mode, []):
            results.add(case, good, why, mode=mode, **detail)
            turns[mode] = detail["turns"][0]
    if len(turns) < 2:
        results.add("L11-overlap", False, "; ".join(errors) or "thiếu một lượt", mode="auto+think")
        return
    (a, b), (c, d) = map(span, (turns["auto"], turns["think"]))
    common = (min(b, d) - max(a, c)) / 1000
    results.add("L11-overlap", common > 0, "" if common > 0 else "hai lượt chạy nối tiếp, không chồng nhau", mode="auto+think", turns=[{**turns[m], "mode": m} for m in ANY], overlap_s=round(common, 1),
                spans_s=[round((b - a) / 1000, 1), round((d - c) / 1000, 1)], queued_s=[round((span(turns[m])[0] - turns[m]["trail"][0][1]) / 1000, 1) for m in ANY], terminals=2, repos=2)


def two(live, results):
    """Bài xung đột và hủy của V6, với tên ca tách riêng: nó không nói gì về chồng thời gian."""
    add = results.add
    results.add = lambda case, *a, **d: add({"L11": "L11-conflict"}.get(case, case), *a, **d)
    v6.two(live, results)


def window(live, results, app):
    """Từ cửa sổ terminal thật: Ctrl+V, một câu không dấu, và câu trả lời phải đọc đúng ảnh."""
    import random
    from gui_terminal import Display, GuiTerminal, version
    awake(live)
    display, size = Display(), (terminal_module.ROWS, terminal_module.COLS)
    with tempfile.TemporaryDirectory(prefix="ntl-anh-") as tmp:
        facts_of = [v6.picture(f"{tmp}/a.png", random.SystemRandom())]
        made, terminal = v6.Terminal, None
        v6.Terminal = lambda argv, cwd, env: GuiTerminal(app, display, argv, cwd, env)
        try:
            tui = Tui(live, "--no-browser")
            terminal = tui.term
            display.picture(f"{tmp}/a.png")
            terminal.keys("\x16", 3)
            shown = terminal.wait("[Image 1]", 10)
            # Bàn phím của X server thử chỉ có chữ không dấu.
            _, screen, seen = tui.ask("xem anh gui kem. viet dung mot dong: so trong anh, roi tung hinh va mau cua no bang tieng viet co dau. khong doc ma.")
            shapes, number = facts_of[0]
            answer = flat(screen).lower()
            missing = [str(number)] * (str(number) not in answer) + [s for _, s, _ in shapes if flat(s) not in answer and flat(s.removeprefix("hình ")) not in answer] + [c for _, _, c in shapes if flat(c) not in answer]
            if not shown or not seen["all_viewed"]:
                missing.append("ảnh không vào ô nhập" if not shown else "GPT không mở ảnh")
            results.add(f"L10-{app}", not missing, ", ".join(missing), app=version(app), display=display.name, keys="XTEST, Ctrl+V", **seen)
        finally:
            v6.Terminal = made
            if terminal:
                terminal.close()
            display.close()
            terminal_module.ROWS, terminal_module.COLS = size


def ui(live, results):
    if live.mode == "think":
        settle(live)
    v61.ui(live, results)


def cut(live, results):
    """Người dùng đóng OpenCode giữa lượt. Lời của ChatGPT về sau đó vẫn là của họ, và không ai hỏi lại ChatGPT."""
    tag, a, b = secrets.token_hex(3), secrets.randbelow(900) + 100, secrets.randbelow(900) + 100
    tui = Tui(live)
    try:
        before = (tui.link() or {}).get("last_turn") or {}
        for char in f"Không cần đọc mã. Viết khoảng 120 từ về kiểm thử phần mềm, rồi dòng cuối đúng là {tag}-<kết quả của {a} + {b}>":
            tui.term.keys(char, 0.004)
        tui.term.keys("\r", 0.5)
        turn, end = None, time.time() + 180
        while time.time() < end and not turn:
            tui.term.pump(0.3)
            link = tui.link() or {}
            last = link.get("last_turn") or {}
            if last.get("id") not in (None, before.get("id")) and last["state"] in ("SENT", "STARTED"):
                turn, session = last, link["session"]
    finally:
        tui.close()
    if not turn:
        raise Stop("yêu cầu chưa tới đoạn chat trong 180 giây")
    mine = lambda: next(l for l in live.links() if l["session"] == session)
    end = time.time() + 240
    while not mine()["answer_unseen"] and time.time() < end:
        time.sleep(1)
    kept = mine()
    tui = Tui(live, "--session", session)
    try:
        for char in "/ntl-report":
            tui.term.keys(char, 0.03)
        tui.term.pump(0.8)
        tui.term.keys("\r", 1)
        seen = tui.term.wait("CHƯA HIỆN", 20)
        for _ in range(12):
            if f"{tag}-{a + b}" in flat(tui.term.screen()):
                break
            tui.term.keys("\x1b[6~", 0.4)
        shown = f"{tag}-{a + b}" in flat(tui.term.screen())
        tui.term.pump(8)
    finally:
        tui.close()
    after = mine()["last_turn"]
    why = [w for good, w in [(kept["answer_unseen"], "lời của ChatGPT không được giữ"), (seen and shown, "/ntl-report không hiện lời đó"), (after["id"] == turn["id"], "có lượt mới"), (sum(s == "SENT" for s, _ in after["trail"]) == 1, "gửi lại")] if not good]
    results.add("R3", not why, "; ".join(why), turns=[after], sends=1, clicks=after["clicks"], carried=after["carried"], facts=facts(live, session, live.mode))


def lost_tunnel(live, results):
    """Chỉ tunnel-client do chính binary đang thử khởi động."""
    status = v61.ntl(live.ntl, "tunnel", "status")
    for path in pathlib.Path("/proc").glob("[0-9]*"):
        try:
            if b"tunnel-client\0run\0" in (path / "cmdline").read_bytes():
                os.kill(int(path.name), 9)
        except OSError:
            pass
    time.sleep(1)
    dead = v61.ntl(live.ntl, "tunnel", "status").get("ready") is not True
    v61.small(live, results, ["L9-tunnel"], tunnel_was_ready=status.get("ready"), tunnel_killed=dead)


def awake(live):
    """Lấy lại đoạn chat đã lưu bằng chính ntl go, chưa gửi gì. Cho các ca sau đó mở bằng --no-browser."""
    if any(l["card"] == "open" for l in live.links()):
        return
    tui = Tui(live)
    tui.term.pump(30)
    tui.close()


def pictures(live, results, case):
    awake(live)
    v61.pictures(live, results, case)


def hidden(live, results):
    lives = [v6.Live(live.ntl, m) for m in ANY]
    for one in lives:
        awake(one)
    small_now, total = v61.minimize(live.ntl)
    if not total or small_now != total:
        raise Stop(f"chỉ thu nhỏ được {small_now}/{total} cửa sổ")
    began = time.time()
    time.sleep(660)
    for one in lives:
        v61.small(one, Results(one, results.manifest), ["NEN-THU-NHO"], minimized=total, hidden_s=round(time.time() - began))


CASES = {"modes": ("L5-positive", modes), "new": ("L4-nho", v61.new), "ask": ("L3", ask), "alive": ("L0-B", lambda *a: v61.small(*a, ["L0-B"])), "closed": ("L0-C", lambda *a: v61.small(*a, ["L0-C", "R2"], closed=True)),
         "overlap": ("L11-overlap", overlap), "two": ("L6", two), "ui": ("L10-ui", ui), "cut": ("R3", cut), "tunnel": ("L9-tunnel", lost_tunnel), "images": ("L10-anh", lambda *a: pictures(*a, "L10-anh")), "pdf": ("L10-pdf", lambda *a: pictures(*a, "L10-pdf")),
         "tray": ("L10-khay", lambda *a: pictures(*a, "L10-khay")), "xfce": ("L10-xfce", lambda *a: window(*a, "xfce")), "vscode": ("L10-vscode", lambda *a: window(*a, "vscode")), "hidden": ("NEN-THU-NHO", hidden)}
BOTH = {"modes", "overlap"}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--mode", choices=ANY, default="auto")
    parser.add_argument("--ntl", required=True, help="đường dẫn tuyệt đối của binary cần thử")
    parser.add_argument("--manifest", type=pathlib.Path)
    parser.add_argument("--again", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("cases", nargs="+", choices=[*CASES, "status"])
    args = parser.parse_args()
    if not os.path.isabs(args.ntl):
        parser.error("--ntl phải là đường dẫn tuyệt đối")
    manifest = json.loads(args.manifest.read_text()) if args.manifest else None
    if manifest and (why := check(args.ntl, manifest)):
        raise SystemExit(f"FAIL {why}")
    STATE.mkdir(parents=True, exist_ok=True, mode=0o700)
    if args.cases == ["status"]:
        for r in json.loads((STATE / "results.json").read_text()) if (STATE / "results.json").exists() else []:
            print(r["result"], r["case"], r["mode"], r["stage"], "bản này" if r["binary_sha256"] == sha(args.ntl) else "bản khác", r["why"][:200])
        return
    # Hai lần chạy cùng lúc dùng chung repo mồi, phiên và sổ kết quả.
    alone = open(STATE / "lock", "w")
    try:
        fcntl.flock(alone, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        raise SystemExit("DỪNG: một lần chạy khác đang dùng các repo mồi")
    tunnel = v61.ntl(args.ntl, "tunnel", "status" if args.dry_run else "start")
    offered = {m["mode"]: m["in_models"] for m in v61.ntl(args.ntl, "modes")["modes"]}
    ready = {"tunnel sẵn sàng": tunnel.get("ready"), "tunnel dẫn tới đúng bản này": tunnel.get("other_build") is False and v61.served(args.ntl) == [sha(args.ntl)],
             "đã xác nhận gói Free": v61.ntl(args.ntl, "browser", "status")["account"] == "free", "cả hai chế độ còn hạn xác nhận": all(offered.values())}
    for name, good in ready.items():
        print("PASS" if good else "CHƯA", name)
    if args.dry_run or not all(ready.values()):
        raise SystemExit(0 if all(ready.values()) else 6)
    v6.Tui = v61.Tui = Tui
    for case in args.cases:
        vt = pathlib.Path("/sys/class/tty/tty0/active").read_text().strip()
        if os.environ.get("XDG_VTNR") and vt != f"tty{os.environ['XDG_VTNR']}":
            raise SystemExit("DỪNG: màn hình đang khóa, trình duyệt không chạy được. Mở khóa rồi chạy lại")
        live = v6.Live(args.ntl, args.mode)
        results, (name, run) = Results(live, manifest), CASES[case]
        if results.done(name, "auto+think" if case in BOTH else None) and not args.again:
            print("BỎ QUA", name, args.mode, "đã PASS với đúng ứng viên và bài thử này")
            continue
        try:
            run(live, results)
        except Stop as why:
            results.add(name, False, f"DỪNG: {why}"[:600], mode="auto+think" if case in BOTH else None)


if __name__ == "__main__":
    main()
