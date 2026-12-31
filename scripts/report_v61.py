#!/usr/bin/env python3
"""Báo cáo V6.1 ghép từ kết quả máy, không gõ tay kết quả nào.

  report_v61.py build --manifest M --live results.json --ci ci-local.json --soak soak.json --bench bench.json
  report_v61.py check          chấm docs/v6-1-report.json và docs/v6-1-matrix.md, rồi chấm chính bộ chấm bằng báo cáo bị làm sai

docs/v6-1-items.json là phần người viết: mục nào dựa vào ca nào, lời giải thích, giới hạn. Trạng thái PASS của một mục chỉ đứng khi mọi ca nó
nêu đều PASS bằng đúng ứng viên. Ca đã FAIL rồi chạy lại vẫn nằm trong báo cáo.
"""
import argparse, copy, json, pathlib, re, subprocess
from cases import ok

ROOT = pathlib.Path(__file__).resolve().parent.parent
# Báo cáo của một bản đã xong: tệp test và phần đổi sau ứng viên là của commit này, không phải của mã hiện tại.
FINAL = "8cc60d5570ffe4c593c4425b76c54d0ffb7a5194"
DOCS = ROOT / "docs"
ITEMS, REPORT, MATRIX = DOCS / "v6-1-items.json", DOCS / "v6-1-report.json", DOCS / "v6-1-matrix.md"
STATUS = {"PASS", "PARTIAL", "BLOCKED", "FAIL", "NOT_RUN"}
KINDS = {"UNIT", "MOCK", "REAL_BROWSER_FIXTURE", "REAL_OPENCODE", "REAL_GPT_FREE", "USER_CONFIRMED"}
WANTED = ["P0-01", "P0-02", "P0-03", "P0-04", "ATT-01", "ATT-02", *(f"P1-0{n}" for n in range(1, 9))]
SECRET = re.compile(r"[0-9a-f]{16}\.[0-9a-f]{24,}|sk-[A-Za-z0-9]{12}|chatgpt\.com/c/|open_relay với code")
# Sau ứng viên chỉ được đổi lời, và chính bộ chấm này: nó không nằm trong binary hay trong các ca thật.
WORDS = re.compile(r"^(docs/|README|CHANGELOG|scripts/report_v61\.py$)")


def git(*args):
    return subprocess.run(["git", "-C", ROOT, *args], capture_output=True, text=True)


def key(row):
    return row["case"], row["mode"], row["attempt"], row["binary_sha256"]


def accepted(report):
    """Ca đạt bằng đúng ứng viên: (ca, chế độ)."""
    mine = report["candidate"]["binary_sha256"]
    return {(r["case"], r["mode"]) for r in report["live"] if r["result"] == "PASS" and r["binary_sha256"] == mine and r["stage"] == "candidate"}


def problems(report):
    bad, candidate = [], report["candidate"]
    mine, source = candidate["binary_sha256"], candidate["source_sha"]
    if not candidate["source_clean"]:
        bad.append("ứng viên build từ cây chưa sạch")
    keys = [key(r) for r in report["live"]]
    bad += [f"kết quả trùng: {k[:3]}" for k in sorted(set(keys)) if keys.count(k) > 1]
    for r in report["live"]:
        name = f"{r['case']} {r['mode']} lần {r['attempt']}"
        if r["result"] not in ("PASS", "FAIL"):
            bad.append(f"{name}: kết quả lạ")
        if r["stage"] == "candidate" and (r["source_sha"] != source or r["binary_sha256"] != mine):
            bad.append(f"{name}: nhãn candidate nhưng của bản khác")
        if r["result"] == "PASS":
            if r.get("mock") or r["evidence"] != "REAL_GPT_FREE":
                bad.append(f"{name}: PASS mà không phải ChatGPT Free thật")
            if r["served_sha256"] != [r["binary_sha256"]]:
                bad.append(f"{name}: MCP server chạy bản khác")
            # Ca hai phiên ghi một số cho mỗi phiên.
            each = lambda name: r[name] if isinstance(r.get(name), list) else [r.get(name)]
            if any(n not in (None, 1) for n in each("sends")) or any(each("clicks")):
                bad.append(f"{name}: PASS mà gửi {r.get('sends')} tin, bấm {r.get('clicks')} lần")
            if r["case"].startswith("L10") and (not r.get("sent_files") or not r.get("all_viewed")) and r["case"] != "L10-ui":
                bad.append(f"{name}: PASS mà GPT không mở đủ ảnh")
        if r.get("carried") and r["mode_source"] != "UNKNOWN":
            bad.append(f"{name}: đoạn chat do thẻ mở mà khẳng định chế độ")
    done = accepted(report)
    ids = [i["id"] for i in report["items"]]
    if ids != WANTED:
        bad.append(f"danh sách mục phải đúng 14 mục theo thứ tự, đang có {ids}")
    for item in report["items"]:
        if item["status"] not in STATUS or not item["kinds"] or not set(item["kinds"]) <= KINDS:
            bad.append(f"{item['id']}: trạng thái hoặc loại bằng chứng lạ")
        missing = [f"{c} {m}" for c, m in item["cases"] if (c, m) not in done]
        if item["status"] == "PASS" and missing:
            bad.append(f"{item['id']}: PASS nhưng ứng viên chưa đạt {', '.join(missing)}")
        if "REAL_GPT_FREE" in item["kinds"] and not item["cases"]:
            bad.append(f"{item['id']}: nêu REAL_GPT_FREE mà không chỉ ca nào")
        if item["status"] != "PASS" and not item["limits"]:
            bad.append(f"{item['id']}: chưa PASS thì phải nói còn thiếu gì")
        for test in item["tests"]:
            if git("cat-file", "-e", f"{FINAL}:{test.split('::')[0]}").returncode:
                bad.append(f"{item['id']}: không có {test}")
    ci = report["ci"]
    if ci["tested_sha"] != source or ci["result"] != "PASS":
        bad.append("CI cục bộ không phải của mã đã build ra ứng viên")
    if sum(ci["suites"].values()) != ci["counts"]["PASS"] or ci["counts"]["FAIL"] or ci["counts"]["SKIPPED"]:
        bad.append(f"số phép thử theo nhóm cộng ra {sum(ci['suites'].values())}, tổng ghi {ci['counts']}")
    for name in ("soak", "bench"):
        if report[name]["binary_sha256"] != mine:
            bad.append(f"{name} đo bằng bản khác")
    soak = report["soak"]
    if soak["minutes"] < 60 or soak["lost"] or soak["doubled"] or soak["foreign"] or soak["bad"]:
        bad.append("soak chưa đủ 60 phút hoặc có lượt mất, trùng, lạc")
    if SECRET.search(json.dumps(report, ensure_ascii=False)):
        bad.append("báo cáo chứa mã ghép, khóa hoặc liên kết đoạn chat")
    return bad


def matrix(report):
    c, out = report["candidate"], []
    say = out.append
    say("# Ma trận V6.1\n\nSinh từ `v6-1-report.json` bằng `scripts/report_v61.py build`. Không sửa tay.\n")
    say(f"Ứng viên: `{c['binary_sha256']}`, phiên bản {c['version']}, mã `{c['source_sha']}`, cây sạch: {'có' if c['source_clean'] else 'KHÔNG'}.")
    say(f"OpenCode {c['opencode']}, {c['browser']}, tunnel-client {c['tunnel_client']}, {c['rustc']}.\n")
    say("| Mục | Trạng thái | Bằng chứng | Đã chứng minh | Còn thiếu |\n| --- | --- | --- | --- | --- |")
    for i in report["items"]:
        say(f"| {i['id']} {i['title']} | {i['status']} | {', '.join(i['kinds'])} | {i['proved']} | {i['limits'] or '-'} |")
    say("\n## Ca thật với ChatGPT Free bằng ứng viên\n\n| Ca | Chế độ | Lần | Kết quả | Giây | Tin gửi | Thao tác ngoài OpenCode | Đoạn chat | Nguồn chế độ | Lý do hỏng |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for r in report["live"]:
        if r["stage"] == "candidate":
            chat = "mới, do thẻ mở" if r.get("carried") else "đã ghép"
            say(f"| {r['case']} | {r['mode']} | {r['attempt']} | {r['result']} | {r.get('answer_s', '-')} | {r.get('sends', '-')} | {r.get('clicks', '-')} | {chat} | {r['mode_source']} | {r['why'].splitlines()[0][:160] if r['why'] else '-'} |")
    older = [r for r in report["live"] if r["stage"] != "candidate"]
    if older:
        say(f"\nTrong lúc phát triển còn {len(older)} kết quả của bản khác, {sum(r['result'] == 'FAIL' for r in older)} lần FAIL, giữ trong `v6-1-report.json`. Chúng không được tính vào nghiệm thu.")
    ci, soak, bench = report["ci"], report["soak"], report["bench"]
    say(f"\n## Phép thử không cần tài khoản\n\nCI cục bộ trên `{ci['tested_sha']}`: {ci['result']}, {ci['where']}.\n\n| Nhóm | Đạt |\n| --- | --- |")
    out.extend(f"| {n} | {k} |" for n, k in ci["suites"].items())
    say(f"| Tổng | {ci['counts']['PASS']} |")
    say(f"\nSoak {soak['minutes']} phút, {soak['sessions']} phiên trên {soak['projects']} dự án, loại MOCK: {soak['turns']} lượt, mất {soak['lost']}, trùng {soak['doubled']}, lạc phiên {soak['foreign']}. "
        f"p50 {soak['p50_s']} giây, p95 {soak['p95_s']} giây trên {soak['calm_turns']} lượt không có sự cố. Sự cố đã gây: {', '.join(f'{k} {v} lần' for k, v in soak['faults'].items())}. RAM của máy chủ cao nhất {soak['rss_max_mib']} MiB.")
    say("\n## Hiệu năng so với 0.6.0\n\n| Phép đo | 0.6.0 | 0.6.1 |\n| --- | --- | --- |")
    out.extend(f"| {r['name']} | {r['old']} | {r['new']} |" for r in bench["rows"])
    say("")
    return "\n".join(out)


def build(args):
    load = lambda p: json.loads(pathlib.Path(p).read_text())
    human = load(ITEMS)
    # Tên repo, task và màn hình chụp lúc hỏng không cần cho ai khác.
    live = [{k: v for k, v in r.items() if k not in ("actions_by", "repo", "task", "plan")} | {"why": r["why"].split("\n")[0][:200]} for r in load(args.live)]
    report = {"schema_version": 1, "candidate": load(args.manifest), "items": human["items"], "live": live, "ci": {k: v for k, v in load(args.ci).items() if k != "steps"}, "soak": load(args.soak), "bench": load(args.bench)}
    REPORT.write_text(json.dumps(report, ensure_ascii=False, indent=1) + "\n")
    MATRIX.write_text(matrix(report))


def spoil(report):
    """Mỗi cách nói sai một lần. Bộ chấm phải bắt được từng cách."""
    mine = report["candidate"]["binary_sha256"]
    good = next(i for i, r in enumerate(report["live"]) if r["result"] == "PASS" and r["stage"] == "candidate" and r["binary_sha256"] == mine)

    def row(**change):
        return lambda r: r["live"][good].update(change)
    return {
        "binary khác": row(binary_sha256="0" * 64),
        "MCP server của bản khác": row(served_sha256=["0" * 64]),
        "mock được ghi là thật": row(mock=True),
        "gửi hai tin": row(sends=2),
        "một trong hai phiên gửi hai tin": row(sends=[1, 2]),
        "có thao tác tay": row(clicks=1),
        "đoạn chat tự mở mà khẳng định chế độ": row(carried=True, mode_source="MODE_USER_CONFIRMED"),
        "hai dòng cùng một lần chạy": lambda r: r["live"].append(copy.deepcopy(r["live"][good])),
        "bớt một mục": lambda r: r["items"].pop(3),
        "PASS không có ca": lambda r: r["items"][0].update(status="PASS", cases=[["L99", "auto"]]),
        "chưa đạt mà không nói thiếu gì": lambda r: r["items"][0].update(status="PARTIAL", limits=""),
        "CI của mã khác": lambda r: r["ci"].update(tested_sha="0" * 40),
        "tổng phép thử không khớp nhóm": lambda r: r["ci"]["counts"].update(PASS=r["ci"]["counts"]["PASS"] + 31),
        "soak ngắn": lambda r: r["soak"].update(minutes=30),
        "đo bằng bản khác": lambda r: r["bench"].update(binary_sha256="0" * 64),
        "cây chưa sạch": lambda r: r["candidate"].update(source_clean=False),
        "lộ mã ghép": lambda r: r["items"][0].update(proved="0123456789abcdef.0123456789abcdef01234567"),
    }


def sample():
    """Báo cáo nhỏ nhất hợp lệ, để chấm bộ chấm cả khi chưa có báo cáo thật."""
    row = {"case": "L1", "mode": "auto", "attempt": 1, "result": "PASS", "why": "", "evidence": "REAL_GPT_FREE", "stage": "candidate", "source_sha": "b" * 40, "binary_sha256": "a" * 64, "served_sha256": ["a" * 64], "mode_source": "UNKNOWN", "carried": True, "sends": 1, "clicks": 0}
    item = lambda n: {"id": n, "title": "t", "status": "PASS", "kinds": ["UNIT"], "cases": [], "tests": [], "proved": "x", "limits": ""}
    return {"candidate": {"binary_sha256": "a" * 64, "source_sha": "b" * 40, "source_clean": True}, "live": [row], "items": [item(n) for n in WANTED],
            "ci": {"tested_sha": "b" * 40, "result": "PASS", "suites": {"cargo": 2}, "counts": {"PASS": 2, "FAIL": 0, "SKIPPED": 0}}, "bench": {"binary_sha256": "a" * 64},
            "soak": {"binary_sha256": "a" * 64, "minutes": 60, "lost": 0, "doubled": 0, "foreign": 0, "bad": []}}


def check():
    # Thiếu lịch sử thì không kết luận gì, chứ không coi là không có gì đổi.
    ok(git("cat-file", "-e", f"{FINAL}^{{commit}}").returncode == 0, "có đủ lịch sử Git để chấm báo cáo V6.1", "INSUFFICIENT_EVIDENCE: clone thiếu commit")
    base = sample()
    ok(not problems(base), "bộ chấm V6.1 nhận một báo cáo đúng", problems(base))
    for name, change in spoil(base).items():
        wrong = copy.deepcopy(base)
        change(wrong)
        ok(problems(wrong), f"bộ chấm V6.1 bắt được: {name}")
    if not REPORT.exists():
        print("Chưa có docs/v6-1-report.json: ứng viên này chưa nghiệm thu")
        return
    report = json.loads(REPORT.read_text())
    found = problems(report)
    ok(not found, "docs/v6-1-report.json đứng vững", "; ".join(found))
    ok(json.loads(ITEMS.read_text())["items"] == report["items"], "các mục khớp v6-1-items.json")
    ok(matrix(report) == MATRIX.read_text(), "ma trận sinh đúng từ báo cáo")
    source = report["candidate"]["source_sha"]
    diff = git("diff", "--name-only", source, FINAL)
    code = [f for f in diff.stdout.split() if not WORDS.match(f)]
    ok(diff.returncode == 0 and not code, "sau ứng viên chỉ đổi tài liệu", diff.stderr or code[:5])


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("what", choices=["build", "check"])
    for name in ("manifest", "live", "ci", "soak", "bench"):
        parser.add_argument(f"--{name}")
    args = parser.parse_args()
    build(args) if args.what == "build" else check()


if __name__ == "__main__":
    main()
