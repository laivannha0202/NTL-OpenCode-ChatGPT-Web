#!/usr/bin/env python3
"""Sổ kết quả của các bài thử cục bộ: từng ca có tên, không đếm chữ PASS trong log.

  cases.py run NHÓM [--cargo] -- LỆNH…      chạy một nhóm, ghi một dòng JSON vào $NTL_LEDGER, trả đúng mã thoát của lệnh
  cases.py add TÊN                          một ca đạt, cho script bash
  cases.py total SỔ KẾT_QUẢ.json            cộng sổ. Sai mã thoát, nhóm thiếu, nhóm chạy hai lần, ca hỏng hay bỏ qua đều là FAIL
  cases.py self-test                        chứng minh nó không bị log giả, tiến trình chết hay nhóm thiếu đánh lừa

Bài thử Python gọi ok() hoặc skip(). Với --cargo, tên từng test được đối chiếu với `cargo test -- --list`, nên test không chạy cũng lộ ra.
"""
import collections, json, os, pathlib, re, subprocess, sys, tempfile

# Mỗi nhóm phải có, và số ca ít nhất của nó. Bớt ca thì phải sửa số này, và nói vì sao trong commit.
FLOOR = {"cargo": 177, "reports": 74, "no_actions": 7, "plugin": 1, "opencode": 106, "web_auto": 170, "web_think": 165, "browser": 36, "dashboard": 33, "tunnel": 47, "terminals": 12, "package": 22}


def record(verdict, name):
    if path := os.environ.get("NTL_CASES"):
        with open(path, "a") as out:
            out.write(json.dumps({"case": name, "verdict": verdict}, ensure_ascii=False) + "\n")


def ok(condition, name, detail=""):
    record("PASS" if condition else "FAIL", name)
    print(("PASS " if condition else "FAIL ") + name + ("" if condition else f": {detail}"), flush=True)
    if not condition:
        raise SystemExit(1)


def skip(why):
    record("SKIPPED", why)
    print("SKIPPED", why, flush=True)


def cargo_tests(text, verdicts):
    """{tệp test/tên: kết quả}. Cargo in tên tệp test trước các test của nó, cả khi chạy lẫn khi liệt kê."""
    found, binary = {}, "?"
    for line in text.splitlines():
        if at := re.match(r"\s+(?:Running (?:unittests )?(\S+)|Doc-tests (\S+))", line):
            binary = at[1] or f"doc {at[2]}"
        elif verdicts and (at := re.match(r"test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)", line)):
            found[f"{binary}::{at[1]}"] = {"ok": "PASS", "FAILED": "FAIL"}.get(at[2], "SKIPPED")
        elif not verdicts and (at := re.match(r"(\S+): test$", line)):
            found[f"{binary}::{at[1]}"] = "MISSING"
    return found


def run(suite, command, cargo=False):
    with tempfile.NamedTemporaryFile("r", suffix=".jsonl") as cases:
        child = subprocess.Popen(command, env={**os.environ, "NTL_CASES": cases.name}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        text = []
        for line in child.stdout:
            sys.stdout.write(line)
            sys.stdout.flush()
            text.append(line)
        code = child.wait()
        rows = [json.loads(line) for line in cases.read().splitlines()]
    if cargo:
        # Tên tệp ra stderr, tên test ra stdout: gộp lại để giữ đúng thứ tự.
        listed = subprocess.run([*command, "--", "--list"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        wanted = cargo_tests(listed.stdout, False)
        rows += [{"case": name, "verdict": verdict} for name, verdict in ({**wanted, **cargo_tests("".join(text), True)}).items()]
    # Một lệnh không khai ca nào thì chính nó là một ca, đạt hay không theo mã thoát.
    alone = not rows
    if alone:
        rows = [{"case": " ".join(map(os.path.basename, command[:3])), "verdict": "FAIL" if code else "PASS"}]
    seen = collections.Counter()
    for row in rows:
        seen[row["case"]] += 1
        row["variant"] = seen[row["case"]]
    if path := os.environ.get("NTL_LEDGER"):
        with open(path, "a") as out:
            out.write(json.dumps({"suite": suite, "exit_code": code, "alone": alone, "cases": rows}, ensure_ascii=False) + "\n")
    return code if code >= 0 else 128 - code


def total(rows, floor=FLOOR):
    """Kết quả chung và mọi lý do hỏng."""
    why, suites, count = [], collections.Counter(), collections.Counter()
    names = collections.Counter(r["suite"] for r in rows)
    parts = collections.Counter((r["suite"], r["cases"][0]["case"]) for r in rows)
    for (suite, _), times in parts.items():
        if times > 1:
            why.append(f"{suite}: chạy {times} lần trong cùng một sổ")
    for row in rows:
        if row["exit_code"]:
            why.append(f"{row['suite']}: mã thoát {row['exit_code']}")
        for case in row["cases"]:
            count[case["verdict"]] += 1
            suites[row["suite"]] += case["verdict"] == "PASS"
            if case["verdict"] != "PASS":
                why.append(f"{row['suite']}: {case['verdict']} {case['case']}")
    why += [f"thiếu nhóm {name}" for name in floor if name not in names]
    why += [f"{name}: chỉ {suites[name]} ca đạt, cần ít nhất {least}" for name, least in floor.items() if name in names and suites[name] < least]
    return {"result": "FAIL" if why else "PASS", "why": why, "suites": dict(suites),
            "counts": {"PASS": count["PASS"], "FAIL": count["FAIL"], "SKIPPED": count["SKIPPED"], "MISSING": count["MISSING"]}}


def self_test():
    here = str(pathlib.Path(__file__).resolve())
    py = lambda code: [sys.executable, "-c", f"import sys; sys.path.insert(0, {os.path.dirname(here)!r}); from cases import ok, skip; {code}"]

    def ledger(*suites):
        with tempfile.NamedTemporaryFile("r") as out:
            for suite, command in suites:
                subprocess.run([sys.executable, here, "run", suite, "--", *command], env={**os.environ, "NTL_LEDGER": out.name}, stdout=subprocess.DEVNULL)
            return [json.loads(line) for line in out.read().splitlines()]
    want = {"a": 2}
    good = ("a", py("ok(1, 'một'); ok(1, 'hai')"))
    checks = {
        "nhận một sổ đúng": total(ledger(good), want)["result"] == "PASS",
        "chữ PASS trong log không thành ca": total(ledger(("a", py("ok(1, 'một'); print('PASS hai\\nPASS ba')"))), want)["result"] == "FAIL",
        "tiến trình chết giữa chừng": total(ledger(("a", py("ok(1, 'một'); ok(1, 'hai'); import os; os.kill(os.getpid(), 9)"))), want)["result"] == "FAIL",
        "thoát 0 mà thiếu ca": total(ledger(("a", py("ok(1, 'một'); raise SystemExit(0)"))), want)["result"] == "FAIL",
        "một nhóm chạy hai lần": total(ledger(good, good), want)["result"] == "FAIL",
        "thiếu cả nhóm": total(ledger(good), {**want, "b": 1})["result"] == "FAIL",
        "ca bị bỏ qua": total(ledger(("a", py("ok(1, 'một'); ok(1, 'hai'); skip('ba')"))), want)["result"] == "FAIL",
        "test Rust có trong danh sách mà không chạy": {**cargo_tests("     Running tests/x.rs (t)\na: test\nb: test\n", False), **cargo_tests("     Running tests/x.rs (t)\ntest a ... ok\n", True)} == {"tests/x.rs::a": "PASS", "tests/x.rs::b": "MISSING"},
    }
    for name, passed in checks.items():
        ok(passed, f"sổ kết quả: {name}")


def main():
    match sys.argv[1:]:
        case ["run", suite, "--cargo", "--", *command]:
            raise SystemExit(run(suite, command, True))
        case ["run", suite, "--", *command]:
            raise SystemExit(run(suite, command))
        case ["add", name]:
            ok(True, name)
        case ["total", ledger, out]:
            result = total([json.loads(line) for line in pathlib.Path(ledger).read_text().splitlines()])
            pathlib.Path(out).write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
            for why in result["why"]:
                print("FAIL", why)
            print(result["result"], json.dumps(result["counts"]), json.dumps(result["suites"]))
            raise SystemExit(bool(result["why"]))
        case ["self-test"]:
            self_test()
        case _:
            raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
