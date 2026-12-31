#!/usr/bin/env python3
"""Kiểm tra docs/v5-1-report.json. --write để sinh lại docs/v5-1-matrix.md.

Từ chối: thiếu mục hay trường, PASS cần tài khoản thật mà chỉ có mô phỏng, FULL_WEB_REAL thiếu một ca, chế độ nhận là VERIFIED,
và số test không khớp mã nguồn. --ci: thêm docs/ci-local.json phải thuộc lịch sử nhánh này, sau nó chỉ có tài liệu đổi,
và số kiểm tra trong báo cáo khớp với lần CI đó. Chỉ chạy --ci sau khi đã commit báo cáo, vì CI không thể tự ghi SHA của chính nó.
"""
import copy, json, pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPORT, MATRIX, CI = (ROOT / "docs" / n for n in ("v5-1-report.json", "v5-1-matrix.md", "ci-local.json"))
IDS = [f"P0-0{n}" for n in range(1, 5)] + [f"P1-0{n}" for n in range(1, 5)]
STATUSES = {"PASS", "PARTIAL", "BLOCKED", "FAIL", "NOT_RUN"}
ROW = {"id", "title", "symptom", "cause", "changed", "tests", "evidence", "evidence_kind", "status", "missing"}
LEVELS = ["OFFLINE_TEST", "BROWSER_READY", "MANUAL_REAL", "WEB_MCP_REAL", "CHAT_ONLY_REAL", "FULL_WEB_REAL"]
CASES = ["L0", "L1", "L2", "L3", "L4", "L5", "L6", "L7"]
# Mục mà điều kiện đạt nói tới ChatGPT thật, và ca thật mà mỗi mức cần.
NEEDS_LIVE = {"P0-01", "P0-02", "P0-04"}
LEVEL_CASES = {"WEB_MCP_REAL": ["L1"], "CHAT_ONLY_REAL": ["L2"], "FULL_WEB_REAL": ["L1", "L2", "L3", "L4", "L5"]}
DOCS = re.compile(r"docs/|[^/]+\.md$")


def rust_tests():
    return sum(p.read_text().count("#[test]\n") for folder in ("src", "tests") for p in (ROOT / folder).rglob("*.rs"))


def problems(report, tests):
    found = []
    if [r.get("id") for r in report["rows"]] != IDS:
        found.append(f"cần đúng {IDS}")
    for row in report["rows"]:
        name = row.get("id")
        if set(row) != ROW:
            found.append(f"{name}: sai trường {sorted(set(row) ^ ROW)}")
        elif row["status"] not in STATUSES:
            found.append(f"{name}: trạng thái {row['status']}")
        elif row["status"] == "PASS" and name in NEEDS_LIVE and "live_free" not in row["evidence_kind"]:
            found.append(f"{name}: PASS mà không có bằng chứng live_free")
        elif row["status"] != "PASS" and not row["missing"]:
            found.append(f"{name}: {row['status']} mà không nói thiếu gì")
    for mode in ("auto", "think"):
        data = report["modes"][mode]
        if list(data["levels"]) != LEVELS or list(data["cases"]) != CASES or not {*data["levels"].values(), *data["cases"].values()} <= STATUSES:
            found.append(f"{mode}: sai mức hoặc ca")
            continue
        for level, cases in LEVEL_CASES.items():
            if data["levels"][level] == "PASS" and any(data["cases"][c] != "PASS" for c in cases):
                found.append(f"{mode}: {level} PASS nhưng thiếu một trong {cases}")
        if data["levels"]["FULL_WEB_REAL"] == "PASS" and data["clicks_per_turn"] != 0:
            found.append(f"{mode}: FULL_WEB_REAL mà mỗi lượt còn phải bấm")
        if data["mode_evidence"] not in ("MODE_UNVERIFIED", "MODE_USER_CONFIRMED"):
            found.append(f"{mode}: ntl không có cách xác minh chế độ độc lập")
    if report["suites"]["cargo"] != tests:
        found.append(f"báo cáo ghi {report['suites']['cargo']} test Rust, mã có {tests}")
    return found


def self_test(report, tests):
    def broken(change):
        fake = copy.deepcopy(report)
        change(fake)
        return problems(fake, tests)
    assert broken(lambda r: r["rows"].pop()), "thiếu mục lọt qua"
    assert broken(lambda r: r["rows"][0].update(status="PASS", evidence_kind=["mock"])), "PASS bằng mock lọt qua"
    assert broken(lambda r: (r["modes"]["think"]["levels"].update(FULL_WEB_REAL="PASS"), r["modes"]["think"]["cases"].update(L4="NOT_RUN"))), "FULL thiếu ca lọt qua"
    assert broken(lambda r: r["modes"]["auto"].update(mode_evidence="VERIFIED")), "chế độ tự nhận VERIFIED lọt qua"
    assert broken(lambda r: r["suites"].update(cargo=tests + 1)), "đếm sai test lọt qua"


def ci_problems(report):
    git = lambda *a: subprocess.run(["git", "-C", ROOT, *a], capture_output=True, text=True)
    ci = json.loads(CI.read_text())
    sha = ci.get("tested_sha", "")
    if ci.get("result") != "PASS" or not re.fullmatch(r"[0-9a-f]{40}", sha):
        return ["docs/ci-local.json không phải một lần CI đạt với SHA đầy đủ"]
    if git("merge-base", "--is-ancestor", sha, "HEAD").returncode:
        return [f"{sha[:7]} không thuộc lịch sử nhánh này"]
    changed = [f for f in git("diff", "--name-only", sha, "HEAD").stdout.splitlines() if not DOCS.match(f)]
    found = [f"mã đổi sau lần CI {sha[:7]}: {', '.join(changed)}"] if changed else []
    if git("rev-parse", f"{sha}^{{tree}}").stdout.strip() != ci["tested_tree"]:
        found.append("tested_tree không khớp tested_sha")
    if ci["suites"] != report["suites"]:
        found.append(f"số kiểm tra trong báo cáo {report['suites']} khác lần CI {ci['suites']}")
    return found


def render(report):
    out = ["# Ma trận V5.1", "", "Sinh từ `docs/v5-1-report.json` bằng `scripts/check_report_v51.py --write`. Đừng sửa tay.", "",
           f"Ngày {report['observed_at']}, trên {report['environment']}.", "", "## Từng chế độ", "", "| Mức | Auto | Think |", "| --- | --- | --- |"]
    modes = [report["modes"][m] for m in ("auto", "think")]
    out += [f"| {level} | {modes[0]['levels'][level]} | {modes[1]['levels'][level]} |" for level in LEVELS]
    out += [f"| Ai xác nhận chế độ | {modes[0]['mode_evidence']} | {modes[1]['mode_evidence']} |",
            *(f"| {label} | " + " | ".join("chưa đo" if m[key] is None else str(m[key]) for m in modes) + " |"
              for key, label in (("real_turns", "Lượt ChatGPT thật"), ("clicks_per_turn", "Số lần bấm để gửi mỗi lượt"), ("approvals_per_turn", "Số lần duyệt quyền mỗi lượt"))),
            "", "Host giả không chứng minh gì về ChatGPT. Mức có chữ REAL chỉ tính lượt thật.", "", "## Ca thử thật", "", "| Ca | Auto | Think |", "| --- | --- | --- |"]
    out += [f"| {c} {report['case_names'][c]} | {modes[0]['cases'][c]} | {modes[1]['cases'][c]} |" for c in CASES]
    out += ["", "## Từng mục", ""]
    for r in report["rows"]:
        out += [f"### {r['id']} {r['title']}: {r['status']}", "", f"- Hiện tượng: {r['symptom']}", f"- Nguyên nhân: {r['cause']}", f"- Đã sửa: {r['changed']}",
                f"- Kiểm thử: {r['tests']}", f"- Bằng chứng ({', '.join(r['evidence_kind'])}): {r['evidence']}", f"- Còn thiếu: {r['missing'] or 'không'}", ""]
    s = report["suites"]
    out += ["## Số kiểm tra tự động", "", "| Bộ | Số |", "| --- | --- |", f"| `cargo test` | {s['cargo']} |", f"| `web_test.py` Auto | {s['web_auto']} |", f"| `web_test.py` Think | {s['web_think']} |",
            f"| `opencode_test.py` | {s['opencode']} |", f"| `tunnel_test.py` | {s['tunnel']} |", f"| `browser_test.py` | {s['browser']} |", "", "Lần CI: `docs/ci-local.json`, chạy trên máy của chủ repo, không phải GitHub Actions.", ""]
    out += ["## Hiệu năng", "", *report["performance"], "", "## Giới hạn", "", *(f"- {line}" for line in report["limits"]), ""]
    return "\n".join(out)


report, tests = json.loads(REPORT.read_text()), rust_tests()
found = problems(report, tests)
self_test(report, tests)
if "--write" in sys.argv and not found:
    MATRIX.write_text(render(report))
elif not MATRIX.exists() or MATRIX.read_text() != render(report):
    found.append("docs/v5-1-matrix.md không khớp JSON, chạy: scripts/check_report_v51.py --write")
if "--ci" in sys.argv:
    found += ci_problems(report)
for line in found:
    print("FAIL", line)
if found:
    raise SystemExit(1)
print("PASS báo cáo V5.1: 8 mục, không tuyên bố nào vượt bằng chứng" + (", khớp lần CI" if "--ci" in sys.argv else ""))
