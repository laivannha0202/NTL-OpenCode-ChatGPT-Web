#!/usr/bin/env python3
"""Chạy scripts/live_test.py với người dùng giả. Kiểm tra: đủ lượt, câu trả lời sai lượt, dừng khi có lỗi, nhãn mock."""
import json, pathlib, re, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent


def play(wrong_at=None, error_at=None, plan="y"):
    out = pathlib.Path(tempfile.mkdtemp()) / "r.json"
    p = subprocess.Popen([sys.executable, "-u", HERE / "live_test.py", "--out", out], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    text, turn, mode, puzzle, previous = "", 0, "", None, None

    def say(line):
        p.stdin.write(line + "\n")
        p.stdin.flush()
    while char := p.stdout.read(1):
        text += char
        if found := re.search(r"chọn (AUTO|THINK) trên giao diện", text):
            turn, mode, text = turn + 1, found[1].lower(), ""
        elif found := re.search(r"Tính (\d+) \+ (\d+)\. Trả lời đúng một dòng: (\w+) ", text):
            previous, puzzle, text = puzzle, f"{found[3]} {int(found[1]) + int(found[2])}", ""
        elif text.endswith("gói Free? [y/n] "):
            say(plan); text = ""
        elif text.endswith("[auto/think/unknown] "):
            say(mode); text = ""
        elif text.endswith("none: "):
            say("429 cho nguoi.dung@example.com" if turn == error_at else "none"); text = ""
        elif text.endswith("dấu chấm:\n"):
            say((previous if turn == wrong_at else puzzle) + "\n."); text = ""
    p.wait()
    return json.loads(out.read_text())


full = play()
assert full["complete"] and full["evidence_kind"] == "mock" and all(t["confirmed_by"] == "mock" for t in full["turns"]), full
assert [t["requested_mode"] for t in full["turns"]] == ["auto", "auto", "think", "think", "auto", "think", "auto"]
stale = play(wrong_at=3)
assert not stale["complete"] and stale["turns"][2]["challenge_passed"] is False, stale
limited = play(error_at=2)
assert limited["stopped_on"] == "429" and len(limited["turns"]) == 2 and "example.com" not in json.dumps(limited), limited
assert play(plan="n")["turns"] == []
print("PASS live_test: đủ bảy lượt, câu trả lời lượt cũ bị loại, dừng khi lỗi, không ghi email, nhãn mock")
