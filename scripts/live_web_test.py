#!/usr/bin/env python3
"""Kiểm tra scripts/live_web.py không cần tài khoản: chưa đủ điều kiện thì không gửi gì, lượt mock không thành PASS, và
bài thử thêm bắt được bản vá sai. Dùng: scripts/live_web_test.py [ntl]"""
import contextlib, io, json, os, pathlib, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE.parent / "target/release/ntl").resolve())
sys.path.insert(0, str(HERE))

with tempfile.TemporaryDirectory(prefix="ntl-live-") as tmp:
    for name in ("XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME"):
        os.environ[name] = f"{tmp}/{name}"
    os.environ["HOME"] = tmp
    import live_web

    run = lambda *args: subprocess.run([sys.executable, HERE / "live_web.py", "--ntl", NTL, *args], capture_output=True, text=True, stdin=subprocess.DEVNULL)
    for mode in ("auto", "think"):
        for command in ("run", "normal"):
            out = run("--mode", mode, command)
            assert out.returncode == 6 and "chưa gửi gì" in out.stdout and "CHƯA tunnel" in out.stdout, out
    assert "L1=NOT_RUN" in run("status").stdout and run("--help").returncode == 0

    live = live_web.Live(NTL, "think")
    project = live.call("init")["project"]
    assert project["write_policy"] == "ask" and [t["id"] for t in project["tests"]] == ["unit"], project
    turn = {"mock": True, "clicks": 0, "trail": [], "shown_at": 1, "answer_sha256": "x", "conversation_bound": False, "text": "bí mật"}
    assert live_web.judge(True, turn, "")[0] == "FAIL" and live_web.judge(True, {**turn, "mock": False}, "")[0] == "PASS"
    with contextlib.redirect_stdout(io.StringIO()):
        live.save("L2", "FAIL", **live_web.evidence(turn))
    assert "bí mật" not in live.file.read_text() and live.file.stat().st_mode & 0o777 == 0o600

    def fixed(line):
        """Task dán tay với một bản vá cho trước, rồi để check_fix xét."""
        import hashlib
        task = live.call("pack", "--yes", "sửa calc.py")
        old = hashlib.sha256((live.repo / "calc.py").read_bytes()).hexdigest()
        reply = {"schema_version": 1, "task_id": task["task_id"], "base_sha": task["base_sha"], "generation": task["generation"], "tests": ["unit"], "summary": "s",
                 "changes": [{"path": "calc.py", "old_sha256": old, "diff": f'@@ -4,3 +4,3 @@\n def add(a, b):\n     """Trả về a + b."""\n-    return a - b\n+    return {line}\n'}]}
        path = pathlib.Path(tmp, "r.json")
        path.write_text(json.dumps(reply))
        live.call("apply", str(path))
        return live_web.check_fix(live, task["task_id"])
    assert fixed("a + b") == ""
    assert "số âm" in fixed("abs(a) + abs(b)"), "bản vá chỉ đúng với bài thử có sẵn đã lọt qua"
print("PASS live_web: không gửi khi thiếu điều kiện, mock không đạt, bản vá sai bị bắt")
