#!/usr/bin/env python3
"""Trợ lý thử tay với tài khoản ChatGPT Free của chính bạn. Không nằm trong verify.sh, không gọi mạng, không mở trình duyệt.

Bảy lượt: Auto, Auto, Think, Think, Auto, Think, Auto. Mỗi lượt in một khối để bạn dán vào chatgpt.com, rồi nhận câu trả lời
bạn chép về. Mỗi lượt có câu đố riêng, nên câu trả lời của lượt khác không khớp. Lời của bạn về chế độ được ghi là user_observed.
Gặp lỗi, hết hạn mức hoặc bị đòi thanh toán thì dừng ngay, không thử lại và không đổi chế độ.

Dùng: scripts/live_test.py [--out tệp.json]
Khi stdin không phải terminal, mọi bằng chứng mang nhãn mock.
"""
import argparse, json, os, pathlib, re, secrets, sys, time

PLAN = ["auto", "auto", "think", "think", "auto", "think", "auto"]


def ask(question, allowed=None):
    while True:
        print(question, end=" ", flush=True)
        line = sys.stdin.readline()
        if not line:
            raise SystemExit("\ndừng: hết đầu vào")
        answer = line.strip().lower()
        if allowed is None or answer in allowed:
            return answer
        print("Chọn một trong:", ", ".join(allowed))


def pasted():
    print("Dán câu trả lời của ChatGPT, rồi gõ một dòng chỉ có dấu chấm:")
    lines = []
    for line in sys.stdin:
        if line.strip() == ".":
            break
        lines.append(line)
    return "".join(lines)


def main():
    parser = argparse.ArgumentParser(description="Thử tay Auto và Think trên ChatGPT Free")
    parser.add_argument("--out", default=os.path.expanduser("~/.local/state/ntl/live-test.json"))
    args = parser.parse_args()
    kind = "user_observed" if sys.stdin.isatty() else "mock"
    print("Mở chatgpt.com, tự đăng nhập tài khoản Free, mở một đoạn chat mới. Đừng dán khóa, email hay mã nguồn vào đây.")
    turns, stopped = [], None
    free = ask("Trang tài khoản ghi gói Free? [y/n]", ["y", "n"]) == "y"
    for number, mode in enumerate(PLAN if free else [], 1):
        a, b, tag = secrets.randbelow(900) + 100, secrets.randbelow(900) + 100, secrets.token_hex(4)
        print(f"\n== Lượt {number}/{len(PLAN)}: chọn {mode.upper()} trên giao diện, rồi dán khối này\n")
        print(f"Tính {a} + {b}. Trả lời đúng một dòng: {tag} <kết quả>\n")
        picked = ask("Trước khi gửi, giao diện đang hiện chế độ nào? [auto/think/unknown]", ["auto", "think", "unknown"])
        problem = ask("Gửi xong có lỗi, hết hạn mức hay bị đòi thanh toán không? Ghi mã lỗi hoặc none:")
        turn = {"turn": number, "requested_mode": mode, "selected_in_ui": picked, "confirmed_mode": "unknown", "confirmed_by": "none", "model_id": None,
                "started_from": "chatgpt_web", "returned_to": "live_test", "manual_steps": 4, "evidence_kind": kind, "at": int(time.time())}
        turns.append(turn)
        if problem != "none":
            # Chỉ giữ dạng mã, vì thông báo có thể chứa thông tin tài khoản.
            code = re.search(r"\b[45]\d\d\b", problem)
            stopped = turn["error"] = code[0] if code else "other"
            break
        reply = pasted()
        turn["challenge_passed"] = re.search(rf"\b{tag}\b\W*{a + b}\b", reply) is not None
        shown = ask("Sau khi trả lời, giao diện cho thấy lượt này chạy chế độ nào? [auto/think/unknown]", ["auto", "think", "unknown"])
        if shown != "unknown":
            turn.update(confirmed_mode=shown, confirmed_by="user_observed" if kind == "user_observed" else "mock")
    good = lambda mode: sum(1 for t in turns if t["requested_mode"] == mode and t.get("challenge_passed") and t["confirmed_mode"] == mode)
    report = {"account_plan": "free, user_observed" if free else "không phải Free", "evidence_kind": kind, "stopped_on": stopped if free else "not_free",
              "complete": free and len(turns) == len(PLAN) and good("auto") == PLAN.count("auto") and good("think") == PLAN.count("think"),
              # Lượt mở trên web, nên kết quả này không bao giờ chứng minh OpenCode khởi tạo được lượt.
              "proves": "Auto và Think có trên tài khoản này. Không chứng minh OpenCode mở được lượt, cũng không chứng minh MCP", "turns": turns}
    path = pathlib.Path(args.out)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    path.chmod(0o600)
    print(f"\n{'Đủ' if report['complete'] else 'Chưa đủ'} bảy lượt. Đã ghi {path}")


main()
