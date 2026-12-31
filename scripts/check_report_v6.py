#!/usr/bin/env python3
"""Kiểm tra docs/v6-report.json và sinh docs/v6-matrix.md từ đúng tệp đó.

  check_report_v6.py                 kiểm tra, dùng trong verify.sh
  check_report_v6.py --write         sinh lại ma trận
  check_report_v6.py --import FILE   chép kết quả máy đọc được của live_v6.py (results.json) vào báo cáo, bỏ đường dẫn và mã task
  check_report_v6.py --ci            thêm: lần CI cục bộ thuộc nhánh này, sau nó chỉ có tài liệu đổi, và số test khớp

Từ chối: PASS không có bằng chứng, loại bằng chứng không đúng (mock không thành REAL_GPT_FREE), ca chưa chạy mà không nêu cách thử,
lượt thật PASS mà gửi khác một lần, và số test Rust không khớp mã nguồn.
"""
import argparse, copy, json, pathlib, re, subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPORT, MATRIX, CI = (ROOT / "docs" / n for n in ("v6-report.json", "v6-matrix.md", "ci-local.json"))
STATUSES = {"PASS", "PARTIAL", "BLOCKED", "FAIL", "NOT_RUN"}
KINDS = {"UNIT", "MOCK", "REAL_BROWSER_FIXTURE", "REAL_OPENCODE", "REAL_GPT_FREE", "USER_CONFIRMED"}
KEEP = ("case", "mode", "result", "why", "evidence", "binary_sha256", "version", "at", "tools", "tests", "rounds", "retried_after_red", "files", "patch_in", "skill", "answer_s", "clicks", "sends", "card_alive_before",
        "open_s", "recovery", "viewed", "unsupported", "overlapped", "remote_after_cancel", "late_reply_refused", "other_answer_s", "verdict", "independent", "after_review", "before", "after")
ITEMS = {*(f"P0-0{n}" for n in range(1, 5)), *(f"P1-0{n}" for n in range(1, 9))}
LEVELS = {f"L{n}" for n in range(14)}
DOCS = re.compile(r"docs/|[^/]+\.md$")


def rust_tests():
    # Trong tests/ chỉ tính dòng không thụt vào: mã mẫu trong chuỗi cũng có #[test].
    count = lambda folder, pattern: sum(len(re.findall(pattern, p.read_text(), re.M)) for p in (ROOT / folder).rglob("*.rs"))
    return count("src", r"^ *#\[test\]$") + count("tests", r"^#\[test\]$")


def problems(report, tests):
    found = []
    for table, want in (("items", ITEMS), ("levels", LEVELS)):
        if {row["id"] for row in report[table]} != want or len(report[table]) != len(want):
            found.append(f"{table}: thiếu hoặc thừa dòng")
        for row in report[table]:
            if row["status"] not in STATUSES or not set(row["kinds"]) <= KINDS:
                found.append(f"{row['id']}: sai trạng thái hoặc loại bằng chứng")
            if row["status"] == "PASS" and (not row["kinds"] or not row["evidence"]):
                found.append(f"{row['id']}: PASS mà không có bằng chứng")
            if row["status"] != "PASS" and not row.get("missing"):
                found.append(f"{row['id']}: {row['status']} mà không nêu còn thiếu gì")
    for turn in report["turns"]:
        sends = turn.get("sends")
        if turn["result"] == "PASS" and turn["evidence"] == "REAL_GPT_FREE" and any(n != 1 for n in (sends if isinstance(sends, list) else [sends]) if n is not None):
            found.append(f"{turn['case']} {turn['mode']}: PASS mà không gửi đúng một lần")
    if report["suites"]["cargo"] != tests:
        found.append(f"báo cáo ghi {report['suites']['cargo']} test Rust, mã có {tests}")
    return found


def self_test(report, tests):
    def broken(change):
        fake = copy.deepcopy(report)
        change(fake)
        return problems(fake, tests)
    assert broken(lambda r: r["items"][0].update(status="PASS", evidence="")), "PASS không bằng chứng lọt qua"
    assert broken(lambda r: r["items"][0].update(kinds=["REAL"])), "loại bằng chứng lạ lọt qua"
    assert broken(lambda r: r["levels"][0].update(status="NOT_RUN", missing="")), "ca chưa chạy không lý do lọt qua"
    assert broken(lambda r: r["turns"].append({"case": "x", "mode": "auto", "result": "PASS", "evidence": "REAL_GPT_FREE", "sends": 2})), "gửi trùng lọt qua"


def ci_problems(report):
    git = lambda *a: subprocess.run(["git", "-C", ROOT, *a], capture_output=True, text=True)
    ci = json.loads(CI.read_text())
    sha = ci.get("tested_sha", "")
    if ci.get("result") != "PASS" or not re.fullmatch(r"[0-9a-f]{40}", sha) or git("merge-base", "--is-ancestor", sha, "HEAD").returncode:
        return ["docs/ci-local.json không phải một lần CI đạt của nhánh này"]
    changed = [f for f in git("diff", "--name-only", sha, "HEAD").stdout.splitlines() if not DOCS.match(f)]
    found = [f"mã đổi sau lần CI {sha[:7]}: {', '.join(changed)}"] if changed else []
    if ci["suites"] != report["suites"]:
        found.append(f"số kiểm tra trong báo cáo {report['suites']} khác lần CI {ci['suites']}")
    return found


def show(value):
    if value is None:
        return ""
    if isinstance(value, bool):
        return "có" if value else "không"
    if isinstance(value, list):
        return " / ".join(show(v) for v in value)
    return str(value).replace(".", ",") if isinstance(value, float) else str(value)


def render(report):
    out = ["# Ma trận V6", "", "Sinh từ `docs/v6-report.json` bằng `scripts/check_report_v6.py --write`. Đừng sửa tay.", "", f"Ngày {report['observed_at']}, trên {report['environment']}.", "", *report["summary"]]
    for title, key in (("4 P0 và 8 P1", "items"), ("L0 đến L13", "levels")):
        out += ["", f"## {title}", "", "| Mục | Trạng thái | Loại bằng chứng | Đã thấy | Còn thiếu và cách thử |", "| --- | --- | --- | --- | --- |"]
        out += [f"| {r['id']} {r['name']} | {r['status']} | {', '.join(r['kinds'])} | {r['evidence']} | {r.get('missing', '')} |" for r in report[key]]
    out += ["", "## Từng lượt thật với ChatGPT Free", "", "| Ca | Chế độ | Kết quả | Trả lời sau, giây | Lần gửi | Lần bấm trong thẻ | Thẻ sống sẵn | Tự nối lại | Test | Ghi chú |", "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"]
    out += ["| " + " | ".join(show(v) for v in (t["case"], t["mode"], t["result"], t.get("answer_s"), t.get("sends"), t.get("clicks"), t.get("card_alive_before"), t.get("recovery"), " → ".join(t.get("tests") or []), t.get("why"))) + " |" for t in report["turns"]]
    out += ["", *report["turn_notes"], "", "## Thời gian thẻ sống", "", "| Tình huống | Bản | Kết quả |", "| --- | --- | --- |", *(f"| {r['case']} | {r['version']} | {r['result']} |" for r in report["card_life"])]
    out += ["", "## Hiệu năng", "", *report["performance"], "", "## Chi phí", "", *report["cost"], "", "## Số kiểm tra tự động", "", "| Bộ | Số |", "| --- | --- |", *(f"| {k} | {v} |" for k, v in report["suites"].items()), "", "Lần CI: `docs/ci-local.json`, chạy trên máy của chủ repo từ clone sạch, không phải GitHub Actions.",
            "", "## Giới hạn", "", *(f"- {line}" for line in report["limits"]), ""]
    return "\n".join(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--write", action="store_true")
    parser.add_argument("--ci", action="store_true")
    parser.add_argument("--import", dest="source", type=pathlib.Path)
    args = parser.parse_args()
    report, tests = json.loads(REPORT.read_text()), rust_tests()
    if args.source:
        report["turns"] = [{k: row[k] for k in KEEP if k in row} for row in json.loads(args.source.read_text())]
        REPORT.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    found = problems(report, tests)
    self_test(report, tests)
    if args.write and not found:
        MATRIX.write_text(render(report))
    elif not MATRIX.exists() or MATRIX.read_text() != render(report):
        found.append("docs/v6-matrix.md không khớp JSON, chạy: scripts/check_report_v6.py --write")
    if args.ci:
        found += ci_problems(report)
    for line in found:
        print("FAIL", line)
    if found:
        raise SystemExit(1)
    print(f"PASS báo cáo V6: {len(report['turns'])} lượt thật, {len(report['items'])} hạng mục" + (", khớp lần CI" if args.ci else ""))


main()
