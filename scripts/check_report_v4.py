#!/usr/bin/env python3
"""Kiểm tra docs/v4-report.json. --write để sinh lại docs/v4-matrix.md và docs/v4-regressions.md từ JSON.

Từ chối: thiếu, thừa hay trùng mục, số đo không khớp tệp đo, test không tồn tại, PASS cần tài khoản thật mà chỉ có mock,
FULL_WEB thiếu một chiều, và P0-06 PASS khi một lỗi đăng nhập còn mở. Báo cáo V3 có bộ kiểm tra riêng: check_report.py.
"""
import collections, copy, json, pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPORT, MATRIX, REGRESSIONS = (ROOT / "docs" / n for n in ("v4-report.json", "v4-matrix.md", "v4-regressions.md"))
IDS = [f"P0-0{n}" for n in range(1, 7)] + [f"P1-0{n}" for n in range(1, 5)]
STATUSES = ["PASS", "PARTIAL", "BLOCKED", "FAIL", "UNKNOWN"]
KINDS = {"static", "unit", "mock", "local_integration", "user_observed", "live_free", "remote_ci", "published"}
# Các mục mà điều kiện đạt nói tới tài khoản Free thật.
NEEDS_LIVE = {"P0-01", "P0-02", "P0-03", "P1-01", "P1-02"}
ROW = {"id", "summary", "baseline", "diagnosis", "changes", "tests", "commands", "observed", "evidence_kind", "status", "blocker", "next_action"}
BUG = {"id", "item", "claim", "status", "red", "cause", "fix", "tests"}
BUG_ITEM = {"V3-01": "P0-04", "V3-02": "P0-05", "V3-03": "P0-06", "V3-04": "P0-06"}
BUG_STATUS = {"FIXED", "ALREADY_FIXED", "NOT_REPRODUCED", "OPEN"}
LEVELS = ["NONE", "OFFLINE_TEST", "MANUAL", "WEB_MCP", "FULL_WEB"]
# Ba chiều của FULL_WEB. Mỗi chiều phải có bằng chứng live_free riêng của chính chế độ đó.
DIMENSIONS = {"opencode_starts_turn": "OpenCode mở lượt", "mcp_in_same_run": "ChatGPT gọi MCP trong cùng lượt", "reply_in_opencode": "câu trả lời về đúng phiên"}
MODE = {"display_name": "Tên hiển thị", "in_models": "Có trong /models", "provider_state": "Provider", "starts_from": "Điểm khởi tạo", "mode_request": "Cách chọn chế độ",
        "mode_signal": "Tín hiệu xác nhận", "account": "Tài khoản", "real_output": "Đầu ra thật", "streaming": "Streaming", "mcp_read": "MCP đọc", "mcp_write": "MCP ghi",
        "mcp_test": "MCP test", "diff": "Diff", "follow_up": "Hỏi tiếp", "cancel": "Hủy", "last_attested": "Lần xác nhận quyền", "manual_steps_first": "Thao tác tay lượt đầu",
        "manual_steps_next": "Thao tác tay mỗi lượt sau", "cost_source": "Nguồn chi phí", "verified_charge": "Phí đã xác minh"}


def known_tests():
    text = "\n".join(p.read_text() for folder in ("src", "tests") for p in (ROOT / folder).rglob("*.rs"))
    return set(re.findall(r"#\[test\]\s+fn (\w+)", text))


def lookup(measure):
    value = json.loads((ROOT / measure["file"]).read_text())
    for key in measure["path"]:
        value = value[key]
    return value


def problems(report):
    found = []
    ids = [row.get("id") for row in report["rows"]]
    if ids != IDS:
        found.append(f"cần đúng 10 mục theo thứ tự {IDS}, đang có {ids}")
    if sum(report["totals"].values()) != 10 or {s: report["totals"].get(s, 0) for s in STATUSES} != {
            s: sum(row.get("status") == s for row in report["rows"]) for s in STATUSES}:
        found.append(f"tổng trạng thái không khớp 10 mục: {report['totals']}")
    tests = known_tests()
    for row in report["rows"]:
        name = row.get("id")
        if set(row) != ROW:
            found.append(f"{name}: sai trường {sorted(set(row) ^ ROW)}")
            continue
        if row["status"] not in STATUSES:
            found.append(f"{name}: trạng thái {row['status']}")
        if not row["evidence_kind"] or not set(row["evidence_kind"]) <= KINDS:
            found.append(f"{name}: evidence_kind {row['evidence_kind']}")
        if row["status"] == "PASS":
            if name in NEEDS_LIVE and "live_free" not in row["evidence_kind"]:
                found.append(f"{name}: PASS cần live_free, đang có {row['evidence_kind']}")
            if not row["commands"] or any(c["exit_code"] != 0 for c in row["commands"]):
                found.append(f"{name}: PASS cần lệnh đã chạy với mã 0")
        elif not (row["blocker"] and row["next_action"]):
            found.append(f"{name}: {row['status']} phải nêu blocker và next_action")
        found += [f"{name}: không có tệp {c}" for c in (c.split(" ")[0] for c in row["changes"]) if not (ROOT / c).exists()]
        found += [f"{name}: không có test {t}" for t in row["tests"] if t not in tests and not (ROOT / t).exists()]
    if [b.get("id") for b in report["regressions"]] != list(BUG_ITEM):
        found.append("cần đúng bốn lỗi V3-01 đến V3-04")
    for bug in report["regressions"]:
        if set(bug) != BUG or bug["status"] not in BUG_STATUS or bug["item"] != BUG_ITEM.get(bug["id"]):
            found.append(f"{bug.get('id')}: sai trường, trạng thái hoặc mục")
            continue
        found += [f"{bug['id']}: không có test {t}" for t in bug["tests"] if t not in tests]
        row = next((r for r in report["rows"] if r.get("id") == bug["item"]), {})
        if bug["status"] == "OPEN" and row.get("status") == "PASS":
            found.append(f"{bug['item']}: PASS trong khi {bug['id']} còn mở")
    for measure in report["measurements"]:
        try:
            real = lookup(measure)
        except (OSError, KeyError, IndexError, TypeError) as e:
            found.append(f"số đo {measure['name']}: không tìm thấy trong {measure['file']} ({e})")
            continue
        if real != measure["value"]:
            found.append(f"số đo {measure['name']}: ghi {measure['value']}, tệp đo có {real}")
    for mode in ("auto", "think"):
        claims = report["modes"][mode]
        if set(claims) != MODE.keys() | {"implemented", "verified_live", "dimensions"}:
            found.append(f"{mode}: sai trường {sorted(set(claims) ^ (MODE.keys() | {'implemented', 'verified_live', 'dimensions'}))}")
            continue
        if claims["implemented"] not in LEVELS or claims["verified_live"] not in LEVELS:
            found.append(f"{mode}: mức {claims['implemented']}, {claims['verified_live']}")
        missing = [d for d in DIMENSIONS if claims["dimensions"].get(d, {}).get("ok") is not True or claims["dimensions"][d].get("kind") != "live_free"]
        if "FULL_WEB" in (claims["implemented"], claims["verified_live"]) and (missing or claims["in_models"] is not True):
            found.append(f"{mode}: FULL_WEB nhưng thiếu {missing or 'mục trong /models'}")
        if claims["verified_live"] in ("MANUAL", "WEB_MCP") and claims["real_output"] is not True:
            found.append(f"{mode}: mức {claims['verified_live']} đã kiểm chứng cần đầu ra thật")
    return found


def self_test(report):
    """Bộ kiểm tra phải chấp nhận mẫu đúng và bắt được từng mẫu sai, nếu không thì PASS của nó vô nghĩa."""
    def broken(name, edit):
        fake = copy.deepcopy(report)
        edit(fake)
        assert problems(fake), f"mẫu sai lọt qua: {name}"

    def row(r, name):
        return next(x for x in r["rows"] if x["id"] == name)

    def full(r, kind, missing=None):
        mode = r["modes"]["think"]
        mode.update(implemented="FULL_WEB", verified_live="FULL_WEB", in_models=True, real_output=True)
        mode["dimensions"] = {d: {"ok": d != missing, "kind": kind, "note": ""} for d in DIMENSIONS}

    fake = copy.deepcopy(report)
    full(fake, "live_free")
    assert not problems(fake), "mẫu FULL_WEB đủ bằng chứng bị từ chối"
    broken("thiếu mục", lambda r: r["rows"].pop())
    broken("trùng mục", lambda r: r["rows"].__setitem__(1, r["rows"][0]))
    broken("tổng sai", lambda r: r["totals"].__setitem__("PASS", 9))
    broken("số đo giả", lambda r: r["measurements"][0].__setitem__("value", 0.001))
    broken("PASS live bằng mock", lambda r: row(r, "P0-03").update(status="PASS", evidence_kind=["mock"], commands=[{"command": "x", "exit_code": 0}]))
    broken("FULL_WEB bằng mock", lambda r: full(r, "mock"))
    for dimension in DIMENSIONS:
        broken(f"FULL_WEB thiếu {dimension}", lambda r: full(r, "live_free", dimension))
    broken("P0-06 PASS khi lỗi đăng nhập còn mở", lambda r: r["regressions"][3].update(status="OPEN"))
    broken("test không tồn tại", lambda r: r["regressions"][0].update(tests=["khong_co"]))


def cell(value):
    return {True: "Có", False: "Không", None: "–"}.get(value, value) if not isinstance(value, (int, float)) or isinstance(value, bool) else str(value)


def matrix(report):
    lines = ["# Trạng thái 10 mục V4", "", "Sinh từ `docs/v4-report.json` bằng `scripts/check_report_v4.py --write`. Đừng sửa tay.", "",
             f"Đo ngày {report['observed_at']}, trên {report['environment']}. Nền: `{report['baseline_sha'][:12]}`. Mã được đo: `{report['tested_sha'][:12]}`.", "",
             "Tổng: " + ", ".join(f"{report['totals'].get(s, 0)} {s}" for s in STATUSES) + " = 10.", "",
             "| Mục | Nội dung | Trước | Kết quả | Bằng chứng | Trạng thái | Vướng | Việc tiếp |", "| --- | --- | --- | --- | --- | --- | --- | --- |"]
    for r in report["rows"]:
        lines.append(f"| {r['id']} | {r['summary']} | {r['baseline']} | {r['observed']} | {', '.join(r['evidence_kind'])} | **{r['status']}** | {r['blocker'] or '–'} | {r['next_action'] or '–'} |")
    lines += ["", "## Chẩn đoán, thay đổi, kiểm tra", ""]
    for r in report["rows"]:
        lines += [f"### {r['id']}", "", r["diagnosis"], "", "- Thay đổi: " + (", ".join(f"`{c}`" for c in r["changes"]) or "không"),
                  "- Test: " + (", ".join(f"`{t}`" for t in r["tests"]) or "không"),
                  "- Lệnh: " + ("; ".join(f"`{c['command']}` → {c['exit_code']}" for c in r["commands"]) or "chưa chạy được"), ""]
    lines += ["## Theo chế độ", "", "| | Auto | Think |", "| --- | --- | --- |"]
    modes = [report["modes"][m] for m in ("auto", "think")]
    lines.append("| **Mức đã triển khai** | " + " | ".join(m["implemented"] for m in modes) + " |")
    lines.append("| **Mức đã kiểm chứng với tài khoản thật** | " + " | ".join(m["verified_live"] for m in modes) + " |")
    for key, label in MODE.items():
        lines.append(f"| {label} | " + " | ".join(str(cell(m[key])) for m in modes) + " |")
    for key, label in DIMENSIONS.items():
        lines.append(f"| {label[0].upper() + label[1:]} | " + " | ".join(f"{cell(m['dimensions'][key]['ok'])} ({m['dimensions'][key]['note']})" for m in modes) + " |")
    lines += ["", "## Số đo", "", "| Chỉ số | Giá trị | Nguồn |", "| --- | --- | --- |"]
    lines += [f"| {m['name']} | {m['value']} | `{m['file']}` |" for m in report["measurements"]]
    return "\n".join(lines) + "\n"


def regressions(report):
    lines = ["# Bốn lỗi của V3", "", "Sinh từ `docs/v4-report.json` bằng `scripts/check_report_v4.py --write`. Đừng sửa tay.", "",
             f"Bốn lỗi nằm trong mười mục V4, không phải mục riêng. Test đỏ được chạy trên `{report['baseline_sha'][:12]}` trước khi sửa.", "",
             "| Lỗi | Mục | Trạng thái | Nhận định | Thấy gì ở bản cũ |", "| --- | --- | --- | --- | --- |"]
    lines += [f"| {b['id']} | {b['item']} | **{b['status']}** | {b['claim']} | {b['red']} |" for b in report["regressions"]]
    for b in report["regressions"]:
        lines += ["", f"## {b['id']}", "", f"Nguyên nhân: {b['cause']}", "", f"Sửa: {b['fix']}", "", "Test giữ lại: " + ", ".join(f"`{t}`" for t in b["tests"]) + "."]
    return "\n".join(lines) + "\n"


report = json.loads(REPORT.read_text())
found = problems(report)
if not found:
    self_test(report)
for path, text in ((MATRIX, matrix), (REGRESSIONS, regressions)):
    if found:
        break
    if "--write" in sys.argv:
        path.write_text(text(report))
    elif not path.exists() or path.read_text() != text(report):
        found.append(f"{path.name} không khớp JSON, chạy: scripts/check_report_v4.py --write")
for line in found:
    print("FAIL", line)
if found:
    raise SystemExit(1)
print("PASS báo cáo V4: 10 mục, 4 lỗi, số đo khớp tệp đo, không có mức live nào dựa trên mock")
