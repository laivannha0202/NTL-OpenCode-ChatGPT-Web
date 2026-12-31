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

    def card(session, workspace="nha", mode="auto", **more):
        turn = {"id": f"luot-{session}", "state": "ANSWERED", "clicks": 0}
        return {"session": session, "workspace_id": workspace, "mode": mode, "card": "open", "mock": False, "conversation_bound": True, "remote": None, "turn": "ANSWERED", "last_turn": turn, **more}

    def chosen(*links, proof=True, workspace="nha", **asked):
        """Phiên mà script chọn trong repo 'nha', chế độ auto."""
        live = live_web.Live(NTL, "auto")
        live.call = lambda *_: {"workspace_id": workspace, "modes": [{"mode": "auto", "in_models": proof, "missing": None if proof else "quá 7 ngày"}, {"mode": "think", "in_models": True}], "relay": list(links)}
        try:
            return (live.relay(**asked) or {}).get("session")
        except live_web.Stop as why:
            return f"DỪNG {why}"

    failed = []
    for name, got, want in [
        ("hai repo cùng Auto", chosen(card("cua-nha"), card("repo-khac", "la")), "cua-nha"),
        ("chỉ repo khác có thẻ", chosen(card("repo-khac", "la")), None),
        ("chế độ khác trong cùng repo", chosen(card("cua-nha"), card("nghi", mode="think")), "cua-nha"),
        ("thẻ mock đứng sau", chosen(card("cua-nha"), card("gia", mock=True)), "cua-nha"),
        ("phiên chưa ghép thẻ", chosen(card("cua-nha"), card("chua", mock=None, card="closed", turn="CANCELLED")), "cua-nha"),
        ("phiên vừa hủy, chat có thể còn bận", chosen(card("cua-nha"), card("huy", turn="CANCELLED", remote="REMOTE_CANCEL_UNKNOWN")), "cua-nha"),
        ("phiên đang có lượt chạy", chosen(card("cua-nha"), card("ban", turn="STARTED")), "cua-nha"),
        ("thẻ im lặng quá 90 giây", chosen(card("im", card="closed")), None),
        ("chỉ đích danh trong hai thẻ thật", chosen(card("mot"), card("hai"), session="mot"), "mot"),
        ("hai thẻ thật trong một repo", chosen(card("mot"), card("hai")), "DỪNG"),
        ("xác nhận chế độ hết hạn", chosen(card("cua-nha"), proof=False), "DỪNG"),
        ("repo đã bị thu hồi quyền", chosen(card("cua-nha"), workspace=None), "DỪNG"),
    ]:
        if not (got == want or want == "DỪNG" and str(got).startswith("DỪNG")):
            failed.append(f"{name}: chọn {got}, cần {want}")
    tui = object.__new__(live_web.Tui)
    tui.live, tui.session, tui.known = live_web.Live(NTL, "auto"), None, {"cu"}
    tui.live.call = lambda *_: {"workspace_id": "nha", "modes": [], "relay": [card("cu"), card("moi"), card("moi-repo-khac", "la")]}
    if tui.link()["session"] != "moi":
        failed.append(f"phiên vừa mở trong TUI: nhận {tui.session} của repo khác")
    assert not failed, "\n".join(["chọn sai thẻ:", *failed])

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
print("PASS live_web: không gửi khi thiếu điều kiện, mock không đạt, bản vá sai bị bắt, chỉ chọn thẻ của đúng repo và chế độ")
