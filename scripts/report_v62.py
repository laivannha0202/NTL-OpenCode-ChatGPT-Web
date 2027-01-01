#!/usr/bin/env python3
"""Báo cáo V6.2 ghép từ kết quả máy. Không số nào gõ tay.

  report_v62.py build --manifest M --live results.json --ci ci-local.json --soak soak.json --bench bench.json --github github.json
  report_v62.py check          chấm docs/v6-2-report.json và docs/v6-2-matrix.md, rồi chấm chính bộ chấm bằng các báo cáo bị làm sai

docs/v6-2-items.json là phần người viết: mục nào dựa vào ca nào, giới hạn. Một mục PASS chỉ đứng khi mọi ca nó nêu, ở mọi chế độ nó nêu, đã đạt
bằng đúng ứng viên. Khoảng chồng nhau, tập tệp đã mở và số lần gửi được tính lại từ sự kiện, không tin con số ghi sẵn.
"""
import argparse, collections, copy, json, pathlib, re, subprocess
from cases import ok

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
ITEMS, REPORT, MATRIX = DOCS / "v6-2-items.json", DOCS / "v6-2-report.json", DOCS / "v6-2-matrix.md"
STATUS = {"PASS", "PARTIAL", "FAIL", "BLOCKED", "NOT_RUN", "N/A"}
KINDS = {"LOCAL", "MOCK", "WEB_REAL", "USER_CONFIRMED"}
IDS = [*(f"P0-0{n}" for n in range(1, 5)), *(f"P1-0{n}" for n in range(1, 9)), "ATT-01", "ATT-02", *(f"LOCAL-{c}" for c in "ABCD"), *(f"L{n}" for n in range(14)), *(f"R{n}" for n in range(1, 6))]
SECRET = re.compile(r"[0-9a-f]{16}\.[0-9a-f]{24,}|sk-[A-Za-z0-9]{12}|chatgpt\.com/c/|open_relay với code|tunnel_[0-9a-f]{32}|/home/[a-z]")
# Sau ứng viên chỉ được đổi lời và chính bộ chấm này. Nó không nằm trong binary hay trong các ca thật.
WORDS = re.compile(r"^(docs/|README|CHANGELOG|CONTRIBUTING|scripts/report_v62\.py$)")
ENDED = {"ANSWERED", "REPLY_MISSING", "CANCELLED", "EXPIRED"}


def git(*args):
    return subprocess.run(["git", "-C", ROOT, *args], capture_output=True, text=True)


def sent(event):
    return sum(state == "SENT" for state, _ in event["trail"])


def span(event):
    begin = next((at for state, at in event["trail"] if state in ("SENT", "STARTED")), None)
    return begin, event["trail"][-1][1]


def row_problems(row, candidate):
    """Vì sao một dòng PASS không đứng được. Dòng FAIL chỉ cần đúng nguồn gốc."""
    bad, events = [], row["events"]
    if row["stage"] == "CANDIDATE" and (row["binary_sha256"], row["source_sha"]) != (candidate["binary_sha256"], candidate["source_sha"]):
        bad.append("nhãn CANDIDATE nhưng của bản khác")
    if row["stage"] == "CANDIDATE" and row["key"][4] != candidate["parts_sha256"]["live_tests"]:
        bad.append("chạy bằng bài thử khác manifest")
    if row["result"] != "PASS":
        return bad
    if row["evidence"] != "WEB_REAL" or row.get("mock"):
        bad.append("PASS mà không phải ChatGPT thật")
    if row["served_sha256"] != [row["binary_sha256"]]:
        bad.append("MCP server chạy bản khác")
    if not events and row["case"] not in ("L6", "L11-conflict", "L4-take"):
        bad.append("PASS mà không có sự kiện nào")
    for event in events:
        times = [at for _, at in event["trail"]]
        if times != sorted(times) or event["trail"][0][0] != "QUEUED":
            bad.append("mốc thời gian lệch")
        if [s for s, _ in event["trail"]].count("ANSWERED") != 1 or event["trail"][-1][0] not in ENDED:
            bad.append("không có đúng một câu trả lời")
        if sent(event) != 1:
            bad.append(f"gửi {sent(event)} lần")
        if any(s == "NEEDS_CLICK" for s, _ in event["trail"]):
            bad.append("phải bấm Gửi")
        if set(event["files"]) != set(event["viewed"]) or len(event["viewed"]) != len(set(event["viewed"])):
            bad.append("GPT chưa mở đủ từng tệp của lượt này")
    if row["case"].startswith("L10") and not any(e["files"] for e in events):
        bad.append("ca ảnh mà không có tệp nào")
    if any(e["carried"] for e in events) and isinstance(row.get("facts"), dict) and row["facts"].get("mode_source", "UNKNOWN") != "UNKNOWN":
        bad.append("đoạn chat do thẻ mở mà khẳng định chế độ")
    if row["case"] == "L5-positive" and ([e["mode"] for e in events] != ["auto", "think", "auto"] or not row.get("same_tui") or len({e["turn"] for e in events}) != 3 or events[0]["task"] == events[1]["task"]):
        bad.append("không phải ba lượt Auto, Think, Auto riêng biệt trong một TUI")
    if row["case"] == "L11-overlap":
        spans = [span(e) for e in events]
        if len(spans) != 2 or None in (spans[0][0], spans[1][0]) or min(s[1] for s in spans) - max(s[0] for s in spans) <= 0:
            bad.append("hai lượt không chồng nhau theo mốc thời gian")
    return bad


def accepted(report):
    """(ca, chế độ) đã đạt bằng ứng viên. Ca hai chế độ trong một lần chạy tính cho cả hai."""
    done = set()
    for row in report["live"]:
        if row["result"] == "PASS" and row["stage"] == "CANDIDATE" and not row_problems(row, report["candidate"]):
            done |= {(row["case"], mode) for mode in row["mode"].split("+")}
    return done


def problems(report):
    bad, candidate = [], report["candidate"]
    if not candidate.get("source_clean") or not all((candidate.get("parts_sha256") or {"": None}).values()):
        bad.append("manifest thiếu nhóm hoặc build từ cây chưa sạch")
    times = collections.Counter(r["attempt_id"] for r in report["live"])
    bad += [f"trùng attempt_id {name}" for name, n in times.items() if n > 1]
    for row in report["live"]:
        bad += [f"{row['case']} {row['mode']} lần {row['attempt']}: {why}" for why in row_problems(row, candidate)]
    done, ids = accepted(report), [i["id"] for i in report["items"]]
    if ids != IDS:
        bad.append(f"danh sách mục sai: thiếu {sorted(set(IDS) - set(ids))}, lạ {sorted(set(ids) - set(IDS))}")
    for item in report["items"]:
        if item["status"] not in STATUS or not set(item["kinds"]) <= KINDS or (item["status"] not in ("NOT_RUN", "N/A", "BLOCKED") and not item["kinds"]):
            bad.append(f"{item['id']}: trạng thái hoặc loại bằng chứng lạ")
        missing = [f"{c} {m}" for c, m in item["cases"] if (c, m) not in done]
        if item["status"] == "PASS" and missing:
            bad.append(f"{item['id']}: PASS nhưng ứng viên chưa đạt {', '.join(missing)}")
        if "WEB_REAL" in item["kinds"] and not item["cases"]:
            bad.append(f"{item['id']}: nêu WEB_REAL mà không chỉ ca nào")
        if item["status"] == "PASS" and item.get("needs_web") and "WEB_REAL" not in item["kinds"]:
            bad.append(f"{item['id']}: cần ca thật mà chỉ có mô phỏng")
        if item["status"] != "PASS" and not item["limits"]:
            bad.append(f"{item['id']}: chưa PASS thì phải nói còn thiếu gì")
        bad += [f"{item['id']}: không có {t}" for t in item["tests"] if not (ROOT / t).exists()]
    ci = report["ci"]
    if (ci["tested_sha"], ci["result"]) != (candidate["source_sha"], "PASS") or ci["why"]:
        bad.append("kiểm tra cục bộ không phải của mã đã build ra ứng viên, hoặc chưa đạt")
    if sum(ci["suites"].values()) != ci["counts"]["PASS"] or any(ci["counts"][k] for k in ("FAIL", "SKIPPED", "MISSING")):
        bad.append("tổng số ca không khớp các nhóm")
    for name in ("soak", "bench"):
        if report[name]["binary_sha256"] != candidate["binary_sha256"]:
            bad.append(f"{name} đo bằng bản khác")
    soak = report["soak"]
    if soak["minutes"] < 60 or soak["lost"] or soak["doubled"] or soak["foreign"] or soak["bad"]:
        bad.append("soak chưa đủ 60 phút hoặc có lượt mất, trùng, lạc")
    if report["github"]["actions_enabled"] is None and next(i for i in report["items"] if i["id"] == "LOCAL-A")["status"] == "PASS":
        bad.append("LOCAL-A: PASS khi chưa đọc được trạng thái Actions")
    if SECRET.search(json.dumps(report, ensure_ascii=False)):
        bad.append("báo cáo chứa mã ghép, khóa, đường dẫn cá nhân hoặc liên kết đoạn chat")
    return bad


def seconds(row):
    value = row.get("answer_s")
    return " / ".join(map(str, value)) if isinstance(value, list) else "-" if value is None else str(value)


def matrix(report):
    c, out = report["candidate"], []
    say = out.append
    say("# Ma trận V6.2\n\nSinh từ `v6-2-report.json` bằng `scripts/report_v62.py build`. Không sửa tay.\n")
    say(f"Ứng viên: `{c['binary_sha256']}`, {c['version']}, mã `{c['source_sha']}`.")
    say(f"OpenCode {c['opencode']}, {c['browser']}, tunnel-client {c['tunnel_client']}, {c['rustc']}.\n")
    say("| Mục | Trạng thái | Loại | Đã thấy | Còn thiếu |\n| --- | --- | --- | --- | --- |")
    for i in report["items"]:
        say(f"| {i['id']} {i['title']} | {i['status']} | {', '.join(i['kinds']) or '-'} | {i['proved'] or '-'} | {i['limits'] or '-'} |")
    say("\n## Ca thật với ChatGPT Free bằng ứng viên\n\nMột lượt có thể chứng minh vài ca, nên số dòng không phải số tin đã gửi. `script` chỉ gõ vào OpenCode; việc người dùng làm ở cửa sổ khác trong lúc đó không được quan sát.\n")
    say("| Ca | Chế độ | Lần | Kết quả | Giây | Tin gửi | Bấm trong thẻ | Cửa sổ trước → sau | Nguồn chế độ | Ghi chú |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for r in report["live"]:
        if r["stage"] == "CANDIDATE":
            facts = r.get("facts") or {}
            source = facts.get("mode_source") or ", ".join(f"{m}: {f['mode_source']}" for m, f in facts.items() if isinstance(f, dict)) or "-"
            note = r["why"] or (f"chồng nhau {r['overlap_s']} giây" if "overlap_s" in r else r.get("app") or ("đoạn chat mới do thẻ mở" if r.get("carried") else "-"))
            windows = " → ".join(map(str, r["windows"])) if r.get("windows") and r["case"] != "L10-khay" else "-"  # ca khay chạy trên màn hình thử, nơi không thấy cửa sổ của người dùng
            say(f"| {r['case']} | {r['mode']} | {r['attempt']} | {r['result']} | {seconds(r)} | {sum(map(sent, r['events'])) or r.get('sends') or '-'} | {r.get('clicks', 0 if r['events'] else '-')} | {windows} | {source} | {str(note)[:160]} |")
    turns = {e["turn"] for r in report["live"] for e in r["events"]}
    earlier = report.get("earlier", {"turns": 0, "failed": []})
    say(f"\nLượt khác nhau trong bảng: {len(turns)}. Các bản bị loại trước ứng viên này đã dùng thêm {earlier['turns']} lượt, không tính vào nghiệm thu. L6, L11-conflict và ca DỪNG không ghi mã lượt, nên số tin thật cao hơn một ít.")
    if earlier["failed"]:
        say("\nCa hỏng ở các bản bị loại:\n")
        out.extend(f"- {case} {mode}, bản `{binary}`: {why}" for case, mode, binary, why in earlier["failed"])
    ci, soak, bench = report["ci"], report["soak"], report["bench"]
    say(f"\n## Kiểm tra cục bộ\n\n`{ci['tested_sha']}`: {ci['result']}, {ci['where']}.\n\n| Nhóm | Ca đạt |\n| --- | --- |")
    out.extend(f"| {n} | {k} |" for n, k in ci["suites"].items())
    say(f"| Tổng | {ci['counts']['PASS']} |")
    say(f"\nSoak {soak['minutes']} phút với host giả, {soak['sessions']} luồng trên {soak['projects']} dự án, mỗi phiên OpenCode có một Auto và một Think: {soak['turns']} lượt, mất {soak['lost']}, trùng {soak['doubled']}, lạc {soak['foreign']}. "
        f"p50 {soak['p50_s']} giây, p95 {soak['p95_s']} giây. Sự cố: {', '.join(f'{k} {v} lần' for k, v in soak['faults'].items())}. RAM máy chủ cao nhất {soak['rss_max_mib']} MiB.")
    say("\n## Hiệu năng so với 0.6.1\n\n| Phép đo | 0.6.1 | 0.6.2 |\n| --- | --- | --- |")
    out.extend(f"| {r['name']} | {r['old']} | {r['new']} |" for r in bench["rows"])
    g = report["github"]
    say(f"\n## GitHub\n\nActions bật: {'REMOTE_UNVERIFIED' if g['actions_enabled'] is None else g['actions_enabled']}. `origin/main` là `{g['main_sha']}`, còn {len(g['main_workflows'])} tệp workflow: {', '.join(g['main_workflows']) or 'không'}. Nhánh V6.2: {len(g['branch_workflows'])} tệp.\n")
    return "\n".join(out)


def build(args):
    load = lambda p: json.loads(pathlib.Path(p).read_text())
    hide = ("repo", "task", "plan", "notes", "turns", "actions_by", "actions_outside_opencode", "display")
    live = [{k: v for k, v in r.items() if k not in hide} | {"why": r["why"].split("\n")[0][:200]} for r in load(args.live)]
    # Bản bị loại không chứng minh gì cho ứng viên, nhưng lượt đã tốn và ca đã hỏng thì vẫn phải đếm.
    mine, other = [], []
    for row in live:
        (mine if row["binary_sha256"] == load(args.manifest)["binary_sha256"] else other).append(row)
    earlier = {"turns": len({e["turn"] for r in other for e in r["events"]}), "failed": [[r["case"], r["mode"], r["binary_sha256"][:12], r["why"]] for r in other if r["result"] != "PASS"]}
    report = {"schema_version": 2, "candidate": load(args.manifest), "items": load(ITEMS)["items"], "live": mine, "earlier": earlier, "ci": {k: v for k, v in load(args.ci).items() if k != "steps"}, "soak": load(args.soak), "bench": load(args.bench), "github": load(args.github)}
    REPORT.write_text(json.dumps(report, ensure_ascii=False, indent=1) + "\n")
    MATRIX.write_text(matrix(report))


def sample():
    at = lambda *states: [[s, 1000 * n] for n, s in enumerate(states)]
    event = lambda turn, mode, task, files=(): {"turn": turn, "task": task, "mode": mode, "trail": at("QUEUED", "DELIVERED", "SENT", "STARTED", "ANSWERED"), "carried": False, "files": list(files), "viewed": list(files)}
    row = lambda case, mode, events, **more: {"case": case, "mode": mode, "key": [case, mode, 1, "a", "t", "CANDIDATE"], "attempt": 1, "attempt_id": case + mode, "result": "PASS", "why": "", "evidence": "WEB_REAL", "stage": "CANDIDATE", "source_sha": "b" * 40,
                                              "binary_sha256": "a" * 64, "served_sha256": ["a" * 64], "events": events, **more}
    items = [{"id": i, "title": "t", "status": "PASS", "kinds": ["LOCAL"], "cases": [], "tests": [], "proved": "x", "limits": ""} for i in IDS]
    items[0] |= {"kinds": ["WEB_REAL"], "cases": [["L5-positive", "auto"], ["L5-positive", "think"]], "needs_web": True}
    return {"candidate": {"binary_sha256": "a" * 64, "source_sha": "b" * 40, "source_clean": True, "parts_sha256": {"live_tests": "t"}}, "items": items,
            "live": [row("L5-positive", "auto+think", [event("1", "auto", "x"), event("2", "think", "y"), event("3", "auto", "x")], same_tui=True), row("L11-overlap", "auto+think", [event("4", "auto", "x"), event("5", "think", "y")]),
                     row("L10-anh", "think", [event("6", "think", "y", ["att_1", "att_2"])], facts={"mode_source": "USER_CONFIRMED_PROFILE"})],
            "ci": {"tested_sha": "b" * 40, "result": "PASS", "why": [], "suites": {"cargo": 2}, "counts": {"PASS": 2, "FAIL": 0, "SKIPPED": 0, "MISSING": 0}}, "bench": {"binary_sha256": "a" * 64}, "github": {"actions_enabled": False},
            "soak": {"binary_sha256": "a" * 64, "minutes": 60, "lost": 0, "doubled": 0, "foreign": 0, "bad": []}}


SPOILED = {
    "binary khác": lambda r: r["live"][0].update(binary_sha256="0" * 64),
    "MCP server của bản khác": lambda r: r["live"][0].update(served_sha256=["0" * 64]),
    "bài thử khác manifest": lambda r: r["live"][0]["key"].__setitem__(4, "khác"),
    "mock ghi là thật": lambda r: r["live"][0].update(mock=True),
    "chạy nhầm chế độ": lambda r: r["live"][0]["events"][1].update(mode="auto"),
    "hai lần mở ghi là một TUI": lambda r: r["live"][0].update(same_tui=False),
    "một lượt đếm ba lần": lambda r: r["live"][0]["events"].__setitem__(2, copy.deepcopy(r["live"][0]["events"][0])),
    "gửi hai lần": lambda r: r["live"][0]["events"][0]["trail"].insert(3, ["SENT", 2500]),
    "phải bấm mà không nói": lambda r: r["live"][0]["events"][0]["trail"].insert(2, ["NEEDS_CLICK", 1500]),
    "trả lời đến sau khi hủy": lambda r: r["live"][0]["events"][0]["trail"].append(["CANCELLED", 3000]),
    "mốc thời gian lệch": lambda r: r["live"][0]["events"][0]["trail"][1].__setitem__(1, 9000),
    "PASS trùng": lambda r: r["live"].append(copy.deepcopy(r["live"][0])),
    "hai lượt nối tiếp ghi là chồng nhau": lambda r: [step.__setitem__(1, step[1] + 60000) for step in r["live"][1]["events"][1]["trail"]],
    "bỏ quên một ảnh": lambda r: r["live"][2]["events"][0].update(viewed=["att_1"]),
    "mở một ảnh hai lần": lambda r: r["live"][2]["events"][0].update(viewed=["att_1", "att_1"]),
    "ca ảnh không có ảnh": lambda r: r["live"][2]["events"][0].update(files=[], viewed=[]),
    "đoạn chat do thẻ mở mà khẳng định chế độ": lambda r: r["live"][2]["events"][0].update(carried=True),
    "chỉ một chế độ": lambda r: r["live"][0].update(mode="auto"),
    "cần thật mà chỉ mô phỏng": lambda r: r["items"][0].update(kinds=["MOCK"], cases=[]),
    "bớt một mục": lambda r: r["items"].pop(3),
    "chưa đạt mà không nói thiếu gì": lambda r: r["items"][5].update(status="PARTIAL"),
    "manifest thiếu nhóm": lambda r: r["candidate"].update(parts_sha256={"live_tests": "t", "card": None}),
    "cây chưa sạch": lambda r: r["candidate"].update(source_clean=False),
    "kiểm tra của mã khác": lambda r: r["ci"].update(tested_sha="0" * 40),
    "ca cục bộ không chạy": lambda r: r["ci"]["counts"].update(MISSING=1),
    "tổng không khớp nhóm": lambda r: r["ci"]["counts"].update(PASS=3),
    "soak ngắn": lambda r: r["soak"].update(minutes=30),
    "đo bằng bản khác": lambda r: r["bench"].update(binary_sha256="0" * 64),
    "chưa đọc được Actions mà ghi PASS": lambda r: r["github"].update(actions_enabled=None),
    "lộ mã ghép": lambda r: r["items"][0].update(proved="0123456789abcdef.0123456789abcdef01234567"),
}


def check():
    base = sample()
    ok(not problems(base), "bộ chấm V6.2 nhận một báo cáo đúng", problems(base))
    for name, change in SPOILED.items():
        wrong = copy.deepcopy(base)
        change(wrong)
        ok(problems(wrong), f"bộ chấm V6.2 bắt được: {name}")
    if not REPORT.exists():
        print("Chưa có docs/v6-2-report.json: ứng viên này chưa nghiệm thu")
        return
    report = json.loads(REPORT.read_text())
    found, source = problems(report), report["candidate"]["source_sha"]
    ok(not found, "docs/v6-2-report.json đứng vững", "; ".join(found))
    ok(json.loads(ITEMS.read_text())["items"] == report["items"], "các mục khớp v6-2-items.json")
    ok(matrix(report) == MATRIX.read_text(), "ma trận sinh đúng từ báo cáo")
    ok(git("merge-base", "--is-ancestor", source, "HEAD").returncode == 0, "mã của ứng viên thuộc lịch sử nhánh này", "INSUFFICIENT_EVIDENCE: thiếu lịch sử Git hoặc sai nhánh")
    # Like V6.1, compare only the historical release interval. A later branch is a separate acceptance run.
    final = "a588b3c156"
    ok(git("merge-base", "--is-ancestor", source, final).returncode == 0
       and git("merge-base", "--is-ancestor", final, "HEAD").returncode == 0,
       "bản bàn giao V6.2 nằm giữa ứng viên và HEAD")
    diff = git("diff", "--name-only", source, final)
    code = [f for f in diff.stdout.split() if not WORDS.match(f)]
    ok(diff.returncode == 0 and not code, "sau ứng viên chỉ đổi tài liệu và bộ chấm", diff.stderr or code[:5])


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("what", choices=["build", "check"])
    for name in ("manifest", "live", "ci", "soak", "bench", "github"):
        parser.add_argument(f"--{name}")
    args = parser.parse_args()
    build(args) if args.what == "build" else check()


if __name__ == "__main__":
    main()
