#!/usr/bin/env python3
"""Kiểm tra docs/v3-report.json và docs/v3-matrix.md. --write để sinh lại matrix từ JSON.

Từ chối tuyên bố FULL cho một chế độ khi thiếu bất kỳ bằng chứng live_free nào của chính chế độ đó.
"""
import collections, copy, json, pathlib, sys, subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPORT, MATRIX = ROOT / "docs/v3-report.json", ROOT / "docs/v3-matrix.md"
IDS = [f"P0-0{n}" for n in range(1, 5)] + [f"P1-0{n}" for n in range(1, 9)]
FIELDS = {"id", "summary", "baseline", "change", "files", "test_commands", "expected", "observed", "evidence_kind", "status", "blocker", "next_action"}
STATUSES = ["PASS", "PARTIAL", "BLOCKED", "FAIL", "UNKNOWN"]
KINDS = {"static", "unit", "mock", "local_integration", "live_free", "remote_ci", "published"}
# Điều kiện của FULL, kiểm tra riêng cho Auto và Think.
FULL = {"in_models": "có trong /models", "started_in_tui": "khởi tạo từ TUI, không slash command", "mode_confirmed": "ChatGPT xác nhận chế độ",
        "real_reply": "phản hồi thật", "mcp_from_free": "MCP từ tài khoản Free", "controlled_diff": "diff được kiểm soát",
        "red_then_green": "đỏ rồi xanh", "follow_up": "lượt tiếp theo", "no_paid_model": "không gọi model trả phí"}
# Báo riêng, không quyết định FULL.
EXTRA = {"streaming": "streaming", "user_confirmed": "người dùng xác nhận nguồn", "auto_write": "tự ghi không cần duyệt", "invoice": "hóa đơn"}


def once(path):
    """V6.2 đã gỡ GitHub Actions. Tệp của V3 vẫn có trong lịch sử, ở commit cuối của V6.1."""
    return subprocess.run(["git", "-C", ROOT, "cat-file", "-e", f"8cc60d5570ffe4c593c4425b76c54d0ffb7a5194:{path}"], capture_output=True).returncode == 0


def problems(report):
    found = []
    ids = [row.get("id") for row in report["rows"]]
    if ids != IDS:
        found.append(f"cần đúng 12 hàng theo thứ tự {IDS}, đang có {ids}")
    for row in report["rows"]:
        name = row.get("id")
        if set(row) != FIELDS:
            found.append(f"{name}: sai trường {sorted(set(row) ^ FIELDS)}")
            continue
        if row["status"] not in STATUSES:
            found.append(f"{name}: trạng thái {row['status']}")
        if not row["evidence_kind"] or not set(row["evidence_kind"]) <= KINDS:
            found.append(f"{name}: evidence_kind {row['evidence_kind']}")
        if row["status"] != "PASS" and not (row["blocker"] and row["next_action"]):
            found.append(f"{name}: {row['status']} phải nêu blocker và next_action")
        found += [f"{name}: không có tệp {f}" for f in row["files"] if not (ROOT / f).exists() and not once(f)]
    for mode in ("auto", "think"):
        claims = report["modes"][mode]
        if set(claims["evidence"]) != FULL.keys() | EXTRA.keys():
            found.append(f"{mode}: sai danh sách bằng chứng")
            continue
        for key, item in claims["evidence"].items():
            if item["ok"] is not True and item["ok"] is not False and item["ok"] != "UNKNOWN":
                found.append(f"{mode}.{key}: ok phải là true, false hoặc UNKNOWN")
        missing = [k for k in FULL if claims["evidence"][k]["ok"] is not True or claims["evidence"][k]["kind"] != "live_free"]
        if claims["level"] == "FULL" and missing:
            found.append(f"{mode}: tuyên bố FULL nhưng thiếu bằng chứng live_free cho {missing}")
        if claims["level"] not in ("FULL", "WEB_MCP", "MANUAL", "NONE"):
            found.append(f"{mode}: level {claims['level']}")
    return found


def self_test(report):
    """Bộ kiểm tra phải bắt được báo cáo sai, nếu không thì PASS của nó vô nghĩa."""
    def broken(edit):
        fake = copy.deepcopy(report)
        edit(fake)
        return problems(fake)
    assert broken(lambda r: r["modes"]["think"].update(level="FULL")), "FULL thiếu bằng chứng lọt qua"
    assert broken(lambda r: r["rows"].pop()), "thiếu hàng lọt qua"
    assert broken(lambda r: r["rows"].__setitem__(1, r["rows"][0])), "trùng hàng lọt qua"

    def mocked(r):
        r["modes"]["auto"]["level"] = "FULL"
        for item in r["modes"]["auto"]["evidence"].values():
            item.update(ok=True, kind="mock")
    assert broken(mocked), "FULL bằng mock lọt qua"


def render(report):
    count = collections.Counter(row["status"] for row in report["rows"])
    lines = ["# Trạng thái 12 mục V3", "", "Sinh từ `docs/v3-report.json` bằng `scripts/check_report.py --write`. Đừng sửa tay.", "",
             f"Đo ngày {report['observed_at']}, trên {report['environment']}.", "",
             "Tổng: " + ", ".join(f"{count[s]} {s}" for s in STATUSES) + f" = {sum(count.values())}.", "",
             "| Mục | Nội dung | Trước | Kết quả sau | Bằng chứng | Trạng thái | Vướng | Việc tiếp |", "| --- | --- | --- | --- | --- | --- | --- | --- |"]
    for r in report["rows"]:
        lines.append(f"| {r['id']} | {r['summary']} | {r['baseline']} | {r['observed']} | {', '.join(r['evidence_kind'])} | **{r['status']}** | {r['blocker'] or '–'} | {r['next_action'] or '–'} |")
    lines += ["", "## Theo chế độ", "", "| | Auto | Think |", "| --- | --- | --- |",
              f"| **Mức đạt** | {report['modes']['auto']['level']} | {report['modes']['think']['level']} |"]
    word = {True: "Có", False: "Không", "UNKNOWN": "UNKNOWN"}
    for key, label in {**FULL, **EXTRA}.items():
        cells = [report["modes"][m]["evidence"][key] for m in ("auto", "think")]
        lines.append(f"| {label[0].upper() + label[1:]} | " + " | ".join(f"{word[c['ok']]} ({c['note']})" for c in cells) + " |")
    lines += ["", "“Có” trong bảng này kèm nguồn trong ngoặc. Phản hồi mẫu và client giả không tính cho FULL.", ""]
    return "\n".join(lines)


report = json.loads(REPORT.read_text())
found = problems(report)
self_test(report)
if "--write" in sys.argv and not found:
    MATRIX.write_text(render(report))
elif not MATRIX.exists() or MATRIX.read_text() != render(report):
    found.append("docs/v3-matrix.md không khớp JSON, chạy: scripts/check_report.py --write")
for line in found:
    print("FAIL", line)
if found:
    raise SystemExit(1)
print("PASS báo cáo V3: 12 hàng, không có tuyên bố FULL thiếu bằng chứng")
