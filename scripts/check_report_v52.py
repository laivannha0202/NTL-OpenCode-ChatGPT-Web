#!/usr/bin/env python3
"""Kiểm tra docs/v5-2-report.json. --write để sinh lại docs/v5-2-matrix.md.

Từ chối: lượt thật thiếu số đo, PASS cho thẻ còn sống mà vẫn phải dán, bấm, cuộn hay mở cửa sổ, ca chưa thử mà không nói vì sao,
và số test không khớp mã nguồn. --ci: thêm docs/ci-local.json phải thuộc lịch sử nhánh này, sau nó chỉ có tài liệu đổi,
và số kiểm tra trong báo cáo khớp với lần CI đó. Chỉ chạy --ci sau khi đã commit báo cáo, vì CI không thể tự ghi SHA của chính nó.
"""
import copy, json, pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPORT, MATRIX, CI = (ROOT / "docs" / n for n in ("v5-2-report.json", "v5-2-matrix.md", "ci-local.json"))
STATUSES = {"PASS", "PARTIAL", "FAIL", "NOT_RUN"}
TURN = {"case", "mode", "card_alive_before", "pastes", "clicks_to_send", "scrolls", "approvals", "logins", "new_windows", "open_s", "answer_s", "result"}
EFFORT = ("pastes", "clicks_to_send", "scrolls", "approvals", "logins", "new_windows")
DOCS = re.compile(r"docs/|[^/]+\.md$")


def rust_tests():
    return sum(p.read_text().count("#[test]\n") for folder in ("src", "tests") for p in (ROOT / folder).rglob("*.rs"))


def problems(report, tests):
    found = []
    for turn in report["turns"]:
        name = f"{turn.get('mode')}, {turn.get('case')}"
        if set(turn) != TURN or turn["result"] not in STATUSES:
            found.append(f"{name}: sai trường {sorted(set(turn) ^ TURN)}")
        elif turn["card_alive_before"] and turn["result"] == "PASS" and any(turn[k] != 0 for k in EFFORT):
            found.append(f"{name}: thẻ còn sống mà vẫn tốn thao tác hoặc chưa đo")
    for mode in ("auto", "think"):
        kinds = {t["case"] for t in report["turns"] if t["mode"] == mode and t["card_alive_before"] and t["result"] == "PASS"}
        if not {"mở lại", "tiếp theo"} <= kinds and report["modes"][mode] == "PASS":
            found.append(f"{mode}: PASS mà thiếu lượt mở lại hoặc lượt tiếp theo")
    for case in report["cases"]:
        if case["status"] not in STATUSES or not case["evidence"]:
            found.append(f"{case['name']}: thiếu trạng thái hoặc bằng chứng")
    if report["suites"]["cargo"] != tests:
        found.append(f"báo cáo ghi {report['suites']['cargo']} test Rust, mã có {tests}")
    return found


def self_test(report, tests):
    def broken(change):
        fake = copy.deepcopy(report)
        change(fake)
        return problems(fake, tests)
    alive = next(i for i, t in enumerate(report["turns"]) if t["card_alive_before"])
    assert broken(lambda r: r["turns"][alive].update(result="PASS", clicks_to_send=1)), "lần bấm bị giấu lọt qua"
    assert broken(lambda r: r["turns"][alive].update(result="PASS", scrolls=None)), "số chưa đo lọt qua như số 0"
    assert broken(lambda r: r["cases"][0].update(evidence="")), "ca không có bằng chứng lọt qua"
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
    show = lambda v: "chưa đo" if v is None else ("có" if v is True else "không" if v is False else str(v).replace(".", ","))
    out = ["# Ma trận V5.2", "", "Sinh từ `docs/v5-2-report.json` bằng `scripts/check_report_v52.py --write`. Đừng sửa tay.", "",
           f"Ngày {report['observed_at']}, trên {report['environment']}. Binary đã thử thật: {report['binary']}.", "",
           "## Thao tác của từng lượt thật", "",
           "| Chế độ | Lượt | Thẻ còn sống | Dán mã | Bấm gửi | Cuộn | Duyệt | Đăng nhập | Cửa sổ mới | Gõ được sau, giây | Trả lời sau, giây | Kết quả |",
           "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"]
    keys = ("mode", "case", "card_alive_before", *EFFORT, "open_s", "answer_s", "result")
    out += ["| " + " | ".join("" if k == "open_s" and t[k] is None else show(t[k]) for k in keys) + " |" for t in report["turns"]]
    out += ["", *report["turn_notes"], "", "| Mục tiêu với thẻ còn sống | Auto | Think |", "| --- | --- | --- |",
            f"| 0 dán, 0 bấm gửi, 0 cuộn, 0 cửa sổ mới | {report['modes']['auto']} | {report['modes']['think']} |", "", "## Các tình huống khác", "", "| Tình huống | Trạng thái | Bằng chứng |", "| --- | --- | --- |"]
    out += [f"| {c['name']} | {c['status']} | {c['evidence']} |" for c in report["cases"]]
    s = report["suites"]
    out += ["", "## Số kiểm tra tự động", "", "| Bộ | Số |", "| --- | --- |", *(f"| {name} | {s[key]} |" for name, key in (
        ("`cargo test`", "cargo"), ("`web_test.py` Auto", "web_auto"), ("`web_test.py` Think", "web_think"), ("`opencode_test.py`", "opencode"), ("`tunnel_test.py`", "tunnel"), ("`browser_test.py`", "browser"))),
            "", "Lần CI: `docs/ci-local.json`, chạy trên máy của chủ repo, không phải GitHub Actions.", "", "## Giới hạn", "", *(f"- {line}" for line in report["limits"]), ""]
    return "\n".join(out)


report, tests = json.loads(REPORT.read_text()), rust_tests()
found = problems(report, tests)
self_test(report, tests)
if "--write" in sys.argv and not found:
    MATRIX.write_text(render(report))
elif not MATRIX.exists() or MATRIX.read_text() != render(report):
    found.append("docs/v5-2-matrix.md không khớp JSON, chạy: scripts/check_report_v52.py --write")
if "--ci" in sys.argv:
    found += ci_problems(report)
for line in found:
    print("FAIL", line)
if found:
    raise SystemExit(1)
print(f"PASS báo cáo V5.2: {len(report['turns'])} lượt thật, không số 0 nào chưa đo" + (", khớp lần CI" if "--ci" in sys.argv else ""))
