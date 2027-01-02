#!/usr/bin/env python3
"""Nghiệm thu V6.2.2 trên repo mồi. Không đọc hay điều khiển trang ChatGPT."""
import argparse
import contextlib
from functools import cached_property
import hashlib
import json
import os
from pathlib import Path
import random
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True

import live_v6 as v6
from candidate import ROOT, check
from live_budget import BudgetError, Ledger, PDF_PLAN, atomic_json, read_budget, state_root, summary, sync_dir
from live_preflight import alias, dispatched, launched_guard, mcp_children, mode_issues, route_ready, tunnel_identity
from live_v61 import ntl, wrong
from pdf_fixtures import fixtures
from pdf_grade import grade

SCHEMA = 1
CASES = {
    "ui": ("R1", "L10", "L10-ui"), "read": ("L1", "L2"), "ask": ("L1", "L2", "L3"),
    "code": ("L4",), "modes": ("L5",), "overlap": ("L11",),
    "images": ("L10", "L10-anh"), "pdf": ("L10", "L10-pdf", "BUG-PDF-AUTO"),
    "paired-ui": ("L10", "L10-ui"), "paired-pdf": ("L10", "L10-pdf", "BUG-PDF-AUTO"),
}
BOTH = {"modes", "overlap"}
RUN_ID = re.compile(r"[0-9a-f]{24}\Z")
GIT = ["git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgSign=false", "-c", "init.templateDir=", "-c", "user.name=ntl", "-c", "user.email=ntl@localhost"]
PLAN = ROOT / "ban-giao-v6-2-1/pdf-plan.json"
SIZES = (390, 1366, 360, 768, 1280)
UI_ASK = ("Dựa vào ảnh, sửa menu bị tràn ở chiều rộng 390 px. Giữ nguyên nội dung và giao diện desktop. "
          "Xác định đúng component, thêm test tái hiện, sửa trong worktree, chạy lại test rồi báo diff và phần chưa kiểm được. "
          "Giữ các kiểm tra có sẵn, không thêm JavaScript vào trang. Menu dùng được bằng bàn phím, đủ tương phản, "
          "nút và liên kết cao ít nhất 44 px, ba thẻ cùng hàng trên desktop; không cuộn ngang ở 360, 390, 768, 1280 và 1366 px. "
          "Trong lời cuối ghi chính xác mã ở góc trên ảnh và mã trong ghi-chu.txt, không được suy đoán.")
PDF_ASK = ("Mở từng trang PDF dạng ảnh bằng view_attachment; phóng vùng nhỏ nếu cần, không dùng OCR. "
           'Nộp đúng một JSON: {"pages":[{"page":1,"code":"<hai chữ số>","marker":"<màu tiếng Anh>"}]}. '
           "Mỗi trang một phần tử, thứ tự từ 1; giữ số ở dạng chuỗi, không thêm lời dẫn.")


class Blocked(Exception):
    pass


def git(repo, *args):
    return subprocess.run([*GIT, "-C", repo, *args], stdin=subprocess.DEVNULL, capture_output=True, text=True, check=True, timeout=30).stdout.strip()


def query(binary, repo, *args):
    return ntl(binary, *(["--root", str(repo)] if repo else []), *args)


def require(ok, code):
    if not ok:
        raise Blocked(code)


def case_ids(case, mode):
    return tuple(tag for tag in CASES[case] if tag != "BUG-PDF-AUTO" or mode == "auto")


def required_modes(case, mode):
    return ("auto", "think") if case in BOTH else (mode,)


def product_state():
    def xdg(var, fallback):
        return next((p for key in ("NTL_" + var, var) if (p := Path(os.environ.get(key, ""))).is_absolute()), Path.home() / fallback) / "ntl"
    config = xdg("XDG_CONFIG_HOME", ".config")
    try:
        chosen = (config / "active-profile").read_text().strip()
    except FileNotFoundError:
        chosen = "default"
    valid = lambda value: value == "default" or re.fullmatch(r"[0-9a-fA-F]{8}", value)
    told = os.environ.get("NTL_PROFILE", "")
    profile = told if valid(told) else chosen if valid(chosen) else "default"
    folder = xdg("XDG_STATE_HOME", ".local/state")
    return (config, folder) if profile == "default" else (config / "profiles" / profile, folder / "profiles" / profile)


def tasks(run):
    return run.product_paths[1] / "tasks"


def workspace(repo):
    return hashlib.sha256(os.fsencode(repo.resolve())).hexdigest()[:16]


def create_repo(run, number):
    repo = run.folder / f"repo-{number}"
    kit = v6.PAGE if run.case == "ui" else v6.CODE[run.mode][1] if run.case == "code" else {"README.md": "# Kho mồi\n", "tests/test_moi.py": "import unittest\n"}
    marker = secrets.token_hex(6)
    for path, text in {**kit, "ghi-chu.txt": f"ma: {marker}\n"}.items():
        file = repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")
    git(repo, "init", "-q", "-b", "main")
    git(repo, "add", "--", *kit, "ghi-chu.txt")
    git(repo, "commit", "-qm", "Synthetic fixture")
    return repo


def expected_repo(run, repo):
    # Only a synthetic fixture created by this runner. No arbitrary repository is accepted.
    require(repo.parent == run.folder and not repo.is_symlink() and (repo / ".git").is_dir()
            and not (repo / ".git").is_symlink() and not git(repo, "status", "--porcelain"), "FIXTURE_CHANGED")
    meta = run.meta
    require(meta["repos"].get(repo.name) == git(repo, "rev-parse", "HEAD"), "FIXTURE_COMMIT_CHANGED")


def authorize(run, repo):
    expected_repo(run, repo)
    name = "trang" if run.case == "ui" else v6.CODE[run.mode][0] if run.case == "code" else "ghi-chu.txt"
    extra = ["--allow-test-edits", "--auto-path", "tests", "--protect", "tests/test_trang.py", "--protect", "tests/__init__.py"] if run.case == "ui" else []
    answer = query(run.binary, repo, "init", "--write", "auto", "--auto-path", name, "--test", "unit=python3 -m unittest discover -s tests -v", *extra)
    require(isinstance(answer, dict) and (answer.get("project") or {}).get("workspace_id") == workspace(repo), "REPO_INIT_FAILED")


def project_granted(run, repo):
    try:
        project = json.loads((run.product_paths[0] / "projects" / (workspace(repo) + ".json")).read_text())
    except (OSError, ValueError):
        return False
    return (project.get("schema_version") == 1 and project.get("workspace_id") == workspace(repo)
            and project.get("root") == str(repo.resolve()) and project.get("share_acknowledged") is True)


def evidence_events(run, turn, repo):
    task = turn["task_id"]
    require(isinstance(task, str) and re.fullmatch(r"[A-Za-z0-9_-]+", task), "INVALID_TASK_ID")
    folder = tasks(run) / task
    events = [json.loads(line) for line in (folder / "events.jsonl").read_text().splitlines()]
    report = query(run.binary, repo, "report", "--task", task)
    require((report.get("turn") or {}).get("turn_id") == turn["id"], "REPORT_TURN_MISMATCH")
    return events, report


class Run:
    def __init__(self, root, binary, manifest, case, mode, route, terminal, ledger, resume=None):
        self.binary, self.case, self.mode, self.route, self.terminal, self.ledger = binary, case, mode, route, terminal, ledger
        self.id = secrets.token_hex(12)
        self.folder = root / "runs" / self.id
        self.folder.mkdir(parents=True, mode=0o700)
        self.results = []
        self.initial, self.tunnel = {}, None
        self.meta = {"schema": SCHEMA, "run_id": self.id, "case": case, "mode": mode, "route": route, "terminal": terminal,
                     "resume_of": resume, "binary_sha256": manifest["binary_sha256"], "source_sha": manifest["source_sha"],
                     "grader_sha256": manifest["parts_sha256"]["live_tests"], "version": manifest["version"], "repos": {}}
        self.repo = None
        self.observations = []
        atomic_json(self.folder / "run.json", self.meta)
        sync_dir(self.folder.parent)
        sync_dir(root)

    @cached_property
    def product_paths(self):
        return product_state()

    def new_repo(self):
        repo = create_repo(self, len(self.meta["repos"]) + 1)
        self.meta["repos"][repo.name] = git(repo, "rev-parse", "HEAD")
        atomic_json(self.folder / "run.json", self.meta)
        self.repo = repo
        return repo

    def row(self, result, why, *, fixture=None, ids=None, mode=None, **detail):
        live = self.observations
        row = {k: self.meta[k] for k in ("schema", "run_id", "binary_sha256", "source_sha", "grader_sha256", "version", "route", "terminal")}
        row.update(case=self.case, ids=list(ids or case_ids(self.case, self.mode)), mode=mode or self.mode, result=result, why=why,
                   required_modes=required_modes(self.case, self.mode),
                   evidence="REAL_WEB" if live else "UNKNOWN", stage="CANDIDATE", initial=self.initial, fixture=fixture,
                   repo_alias=alias(workspace(self.repo)) if self.repo else None, profile_alias=self.initial.get("profile_alias"),
                   at=int(time.time()), turns=list(live), mode_source=live[-1]["mode_source"] if live else "UNKNOWN",
                   sends=sum(item["sends"] for item in live) if live else None,
                   control_sends=(sum(item["control_sends"] for item in live) if live and all(item["control_sends"] is not None for item in live) else None),
                   script_brave_actions=0, user_brave_actions=None, **detail)
        self.results.append(row)
        atomic_json(self.folder / "results.json", self.results)
        print(json.dumps(row, ensure_ascii=False), flush=True)
        self.observations = []
        return result


def links(run, repo, mode):
    report = query(run.binary, repo, "modes")
    require(report.get("workspace_id") == workspace(repo) and isinstance(report.get("relay"), list), "REPO_SCOPE_UNVERIFIED")
    return [l for l in report["relay"] if l.get("workspace_id") == workspace(repo) and l.get("mode") == mode]


def tui_env():
    keys = {"PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "TERM", "TZ", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY",
            "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE", "DBUS_SESSION_BUS_ADDRESS", "TMPDIR", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy",
            "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS", "NTL_PROFILE"}
    keys |= {f"{prefix}XDG_{area}_HOME" for prefix in ("", "NTL_") for area in ("CONFIG", "STATE", "DATA", "CACHE")}
    return {**{k: v for k, v in os.environ.items() if k in keys or k.startswith("LC_")}, "TERM": "xterm-256color"}


def paired_fixture(repo):
    require(repo == v6.STATE / "moi-trang" and repo.resolve() == repo and (repo / ".git").is_dir()
            and not (repo / ".git").is_symlink(), "PAIRED_FIXTURE_MISSING")
    require(set(git(repo, "ls-files").splitlines()) == set(v6.PAGE)
            and not git(repo, "status", "--porcelain", "--ignored"), "PAIRED_FIXTURE_CHANGED")
    for name, content in v6.PAGE.items():
        path = repo / name
        expected = content.encode()
        require(path.resolve() == path and path.is_file() and path.stat().st_size == len(expected)
                and path.read_bytes() == expected, "PAIRED_FIXTURE_CHANGED")


def paired_link(binary, repo, mode, profile):
    paired_fixture(repo)
    report = query(binary, repo, "modes")
    require(report["workspace_id"] == workspace(repo), "REPO_SCOPE_UNVERIFIED")
    matches = [link for link in report["relay"] if link["workspace_id"] == report["workspace_id"]
               and link["mode"] == mode and link["mock"] is False and link["conversation_bound"] is True
               and alias(link["profile_alias"]) == profile and link["widget_status"] == "LIVE"
               and link["card_hidden"] is False and link["pending"] is False and link["turn"] == "ANSWERED"
               and not link["remote"] and link["answer_unseen"] is False and 0 <= time.time() - link["card_seen_at"] < 15]
    require(len(matches) == 1, "NO_UNIQUE_LIVE_FIXTURE_CARD")
    return matches[0]


def empty_composer(screen, mode):
    lines = screen.splitlines()
    for i in range(len(lines) - 1, 2, -1):
        if "┃" in lines[i] and f"GPT Web Free {mode.capitalize()}" in lines[i]:
            return all(line.strip() == "┃" for line in lines[i-3:i]) and "┃" not in lines[i-4]
    return False


@contextlib.contextmanager
def terminal(run, repo, mode, image=None):
    before = query(run.binary, None, "cost").get("attempt_id")
    env = tui_env()
    argv = [str(run.binary), "go", mode]
    if run.case.startswith("paired-"):
        require(project_granted(run, repo), "REPO_SHARE_REVOKED")
        run.paired = paired_link(run.binary, repo, mode, run.initial["profile_alias"])
        argv.extend(["--session", run.paired["session"], "--no-browser"])
    else:
        argv.append("--new")
    with contextlib.ExitStack() as stack:
        if run.terminal != "pty":
            from gui_terminal import Display, GuiTerminal
            import terminal as geometry
            def restore(rows, cols):
                geometry.ROWS, geometry.COLS = rows, cols
            stack.callback(restore, geometry.ROWS, geometry.COLS)
            display = Display()
            stack.callback(display.close)
            term = GuiTerminal(run.terminal, display, argv, repo, env)
        else:
            display = None
            term = v6.Terminal(argv, repo, env)
        stack.callback(term.close)
        grant = 0
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            screen = term.screen()
            if f"GPT Web Free {mode.capitalize()}" in screen:
                break
            if "What's new in" in screen:
                term.keys("\x1b", 0.6)
            elif "[y/N]" in screen and not grant:
                expected_repo(run, repo)
                require(screen.rstrip().endswith("Đồng ý chia sẻ? [y/N]"), "UNEXPECTED_APPROVAL_PROMPT")
                term.keys("y\r", 0.6)  # Authorized only for this clean synthetic repo; never a Web prompt.
                grant += 1
            term.pump(0.2)
        else:
            raise Blocked("GUARDED_TUI_NOT_READY")
        require(project_granted(run, repo), "REPO_SHARE_NOT_ACKNOWLEDGED")
        launch = query(run.binary, None, "cost")
        require(launched_guard(before, launch), "ACTIVE_GUARD_UNVERIFIED")
        if run.case.startswith("paired-"):
            # A resumed session can show the previous turn's model and pasted images.
            term.pump(2)
            require(empty_composer(term.screen(), mode), "RESUMED_COMPOSER_NOT_EMPTY_OR_MODE_UNVERIFIED")
            tray = query(run.binary, repo, "attach", "--session", run.paired["session"], "list")
            require(tray.get("items") == [], "RESUMED_TRAY_NOT_EMPTY")
        if image:
            if display:
                display.picture(image)
                term.keys("\x16", 2)
            else:
                v6.paste(term, str(image))
            require(term.wait("[Image 1]", 10), "IMAGE_NOT_STAGED_IN_TUI")
        yield term, launch, grant


def observe(run, repo, mode, term, launch, text, fixture=None, timeout=300, grant=0):
    old = links(run, repo, mode)
    old_turns = {l["last_turn"]["id"] for l in old if l.get("last_turn")}
    old_sessions = {l["session"]: l for l in old}
    # Input can wrap, but every fixture prompt is a single line and never contains Enter.
    require(text and "\n" not in text and "\r" not in text, "INVALID_PROMPT")
    if run.terminal == "pty":
        term.keys("\x1b[200~" + text + "\x1b[201~", 0.2)
    else:
        term.paste_text(text)
        # OpenCode folds a long, single-line paste into a chip, not a text preview.
        end = time.monotonic() + 8
        while time.monotonic() < end:
            composer = term.screen()
            if "[Image 1]" in composer and ("[Pasted ~1 lines]" in composer or text.split()[-1] in composer):
                break
            term.pump(0.2)
        else:
            raise Blocked("COMPOSER_INCOMPLETE")
    require(project_granted(run, repo), "REPO_SHARE_REVOKED")
    current = query(run.binary, None, "cost")
    require(current.get("attempt_id") == launch.get("attempt_id") and launched_guard(None, current), "ACTIVE_GUARD_CHANGED")
    active = query(run.binary, repo, "modes")
    require(not mode_issues(active.get("modes"), [mode]), "MODE_CHANGED_BEFORE_ENTER")
    require(any(l.get("mock") is False and l.get("conversation_bound") is True and l.get("profile_alias")
                and alias(l["profile_alias"]) == run.initial["profile_alias"] for l in active.get("relay") or []), "PROFILE_CHANGED_BEFORE_ENTER")
    state = query(run.binary, None, "tunnel", "status")
    require(tunnel_identity(state, run.binary, run.meta["binary_sha256"]) == run.tunnel, "TUNNEL_CHANGED_BEFORE_ENTER")
    if run.case.startswith("paired-"):
        current = paired_link(run.binary, repo, mode, run.initial["profile_alias"])
        require(query(run.binary, repo, "attach", "--session", current["session"], "list").get("items") == [],
                "RESUMED_TRAY_NOT_EMPTY")
        require(all(current[k] == run.paired[k] for k in ("session", "link_generation", "last_turn")),
                "PAIRED_SESSION_CHANGED")
    reserves = run.ledger.reserve(run_id=run.id, case=run.case, mode=mode, binary_sha256=run.meta["binary_sha256"], fixture=fixture, control=True)
    started = time.monotonic()
    term.keys("\r", 0.1)
    seen = set()
    latest = None
    for_state = None
    widget_since = None
    while time.monotonic() - started < timeout:
        term.pump(0.45)
        candidates = [(l, l["last_turn"]) for l in links(run, repo, mode) if l.get("last_turn") and l["last_turn"]["id"] not in old_turns]
        require(len(candidates) < 2, "MULTIPLE_TURNS_AFTER_ONE_ENTER")
        if not candidates:
            continue
        link, turn = candidates[0]
        require(latest is None or latest == turn["id"], "TURN_CHANGED_AFTER_ONE_ENTER")
        latest = turn["id"]
        for_state = link, turn
        if not seen:
            seen = mcp_children(run.tunnel)
        state = turn.get("state")
        if state == "QUEUED" and link.get("widget_status") == "PAIRED_WAITING_FOR_WIDGET":
            if widget_since is None:
                widget_since = time.monotonic()
            elif time.monotonic() - widget_since >= 60:
                break
        else:
            widget_since = None
        # MCP has no delivery ACK. Wait for a scoped tool call or the final
        # submission, never press Enter again while delivery is uncertain.
        if state == "DELIVERY_UNKNOWN" and (link.get("mode_facts") or {}).get("send_path") == "MCP_PAIR_CONFIRM":
            continue
        if state in {"ANSWERED", "CANCELLED", "EXPIRED", "REPLY_MISSING", "DELIVERY_UNKNOWN"}:
            break
        # Do not wait indefinitely for an action that the runner cannot perform.
        if state == "NEEDS_CLICK" or any(word in term.screen() for word in ("USER_ACTION_REQUIRED", "NEEDS_LOGIN", "DELIVERY_UNKNOWN")):
            break
    if for_state is None:
        run.ledger.resolve(reserves, turn=None, prompt="unknown", control="unknown")
        raise Blocked("TURN_UNSEEN_NO_RESEND")
    link, turn = for_state
    key = alias(turn["id"])
    trail = turn.get("trail") or []
    sent = sum(step[0] == "SENT" for step in trail)
    prior = old_sessions.get(link["session"])
    paired = link.get("pairing_receipt")
    control = "unknown"
    pulled = (link.get("mode_facts") or {}).get("send_path") == "MCP_PAIR_CONFIRM"
    if prior and prior.get("pairing_receipt") == paired and prior.get("link_generation") == link.get("link_generation"):
        control = "not_sent"
    elif turn.get("carried") or paired in {"CARD_OPENED", "CONTROL_ACCEPTED"}:
        control = "sent"
    elif paired == "CONTROL_REFUSED":
        control = "not_sent"
    # The confirmed packet travels as a tool result in the pairing turn. Only the
    # pairing message consumed a Web send, even when the tool result lost its ACK.
    prompt = "sent" if sent else "not_sent" if pulled and control == "sent" else "unknown"
    run.ledger.resolve(reserves, turn=key, prompt=prompt, control=control)
    after = query(run.binary, None, "tunnel", "status")
    served = mcp_children(run.tunnel)
    real = (tunnel_identity(after, run.binary, run.meta["binary_sha256"]) == run.tunnel and seen | served == {run.meta["binary_sha256"]}
            and dispatched(link, turn, mode, run.initial["profile_alias"]))
    if not real and widget_since is not None:
        raise Blocked("PAIRED_WAITING_FOR_WIDGET_NO_RESEND")
    require(real, "REAL_ROUTE_NOT_PROVEN_NO_RESEND")
    if run.case.startswith("paired-"):
        require(link["session"] == run.paired["session"] and link["link_generation"] == run.paired["link_generation"]
                and control == "not_sent", "PAIRED_SESSION_CHANGED_NO_RESEND")
    facts = link["mode_facts"]
    proof = {"mode": mode, "route_mode": facts["route_mode"], "turn_id": key, "task_id": alias(turn["task_id"]),
             "mode_source": facts["mode_source"], "state_at_dispatch": facts["state_at_dispatch"], "send_path": facts["send_path"],
             "link_generation": facts["link_generation"], "delivery_state": turn["state"], "observation_time": facts["observation_time"],
             "backend_identity": None, "sends": sent, "control_sends": None if control == "unknown" else int(control == "sent"),
             "trail": trail, "guard_attempt": alias(launch["attempt_id"]), "guard_isolation": launch["isolation"],
             "opencode": launch["opencode_version"], "served_sha256": run.meta["binary_sha256"], "share_approvals": grant,
             "host_approvals_observed": turn.get("clicks"), "elapsed_s": round(time.monotonic() - started, 3),
             "ledger_ids": reserves, "mock": False}
    run.observations.append(proof)
    if turn["state"] != "ANSWERED":
        return turn, term.screen(), None, [], proof
    term.pump(1)
    events, report = evidence_events(run, turn, repo)
    submits = [e["detail"]["result"] for e in events if e.get("event") == "call"
               and e.get("detail", {}).get("tool") == "submit_reply" and e["detail"].get("turn_alias") == key]
    proof.update(reply_count=sum(step[0] == "ANSWERED" for step in trail),
                 shown_in_opencode_at=(report.get("turn") or {}).get("shown_in_opencode_at"),
                 submit_tool_calls=len(submits) if "ACCEPTED" in submits else None)
    return turn, term.screen(), report, events, proof


def proved(proof, report):
    told = (report or {}).get("turn") or {}
    one = (proof["sends"] == 0 and proof["control_sends"] == 1 if proof["send_path"] == "MCP_PAIR_CONFIRM" else proof["sends"] == 1)
    return (one and proof.get("reply_count") == proof.get("submit_tool_calls") == 1
            and proof.get("shown_in_opencode_at") is not None
            and told.get("answers_this_request") is True and proof.get("host_approvals_observed") == 0)


def text_case(run):
    repo = run.new_repo()
    authorize(run, repo)
    marker = (repo / "ghi-chu.txt").read_text().split()[-1]
    with terminal(run, repo, run.mode) as (term, guard, grant):
        own = v6.CODE[run.mode][3] if run.case == "code" else "Gọi ping, rồi đọc ghi-chu.txt. Trả lời đúng mã sau chữ ma. Không sửa gì."
        turn, screen, report, events, proof = observe(run, repo, run.mode, term, guard, own, grant=grant)
        if run.case == "code":
            info = report or {}
            paths = info.get("changed_files") or []
            clean = not git(repo, "status", "--porcelain")
            local = type("Fixture", (), {"repo": repo, "check": v6.CODE[run.mode][2]})()
            own, extra = v6.independent(local, info["patch_file"]) if paths else (False, "NO_PATCH")
            good = (proved(proof, report) and info.get("status") == "DONE" and info.get("patch_in") == "WORKTREE" and clean and own and not extra
                    and paths and all(path in v6.flat(screen) for path in paths) and any(t.get("outcome") == "failed" for t in info.get("before", [])))
            return run.row("PASS" if good else "FAIL", "" if good else "CODE_GRADE_FAILED", main_tree_unchanged=clean, independent_test=own and not extra)
        read = any(e.get("event") == "call" and e.get("detail", {}).get("path") == "ghi-chu.txt" for e in events)
        ping = bool(json.loads((tasks(run) / turn["task_id"] / "run.json").read_text()).get("ping")) if report else False
        good = proved(proof, report) and read and ping and marker in v6.flat(screen)
        if good and run.case == "ask":
            unique = 100 + secrets.randbelow(900)
            _, screen, report, _, proof = observe(run, repo, run.mode, term, guard, f"Viết {unique}, dấu gạch ngang, rồi bốn ký tự đầu của mã bạn vừa trả lời. Không gọi tool.")
            good = proved(proof, report) and f"{unique}-{marker[:4]}" in v6.flat(screen)
    return run.row("PASS" if good else "FAIL", "" if good else "READ_OR_FOLLOWUP_FAILED", mcp_ping=ping, read_fixture=read)


def render_ui(repo, folder, prefix):
    images = [folder / f"{prefix}-{width}.png" for width in SIZES]
    return v6.measure(repo / "trang", SIZES, images), images[0]


def ui_case(run):
    from PIL import Image, ImageDraw, ImageFont
    paired = run.case == "paired-ui"
    repo = run.repo or run.new_repo()
    if not paired:
        authorize(run, repo)
    area = run.folder / "ui"
    area.mkdir(mode=0o700)
    before, image = render_ui(repo, area, "before")
    require(before[0]["overflow"] > 0, "UI_BASELINE_NOT_RED")
    token = secrets.token_hex(5).upper()
    with Image.open(image) as source:
        draw = ImageDraw.Draw(source)
        draw.rectangle((4, 4, 204, 28), fill="white")
        draw.text((8, 6), token, fill="black", font=ImageFont.truetype("DejaVuSans.ttf", 18))
        source.save(area / "input.png")
    source_file = "trang/index.html" if paired else "ghi-chu.txt"
    source = (repo / source_file).read_text()
    marker = source.split("<title>", 1)[1].split("</title>", 1)[0] if paired else source.split()[-1]
    prompt = UI_ASK.replace("mã trong ghi-chu.txt", "tiêu đề HTML sau khi đọc trang/index.html") if paired else UI_ASK
    cold = query(run.binary, None, "browser", "status").get("running") is False
    with terminal(run, repo, run.mode, area / "input.png") as (term, guard, grant):
        turn, screen, report, events, proof = observe(run, repo, run.mode, term, guard, prompt, grant=grant)
    info = report or {}
    told = info.get("turn") or {}
    paths = info.get("changed_files") or []
    after = []
    independent = False
    if (paths and info.get("patch_in") == "WORKTREE" and all(path.startswith(("trang/", "tests/")) for path in paths)):
        local = type("Fixture", (), {"repo": repo, "check": ""})()
        independent, _ = v6.independent(local, info["patch_file"])
        with tempfile.TemporaryDirectory(prefix="ntl-live-ui-") as tmp:
            checkout = Path(tmp) / "repo"
            subprocess.run([*GIT, "clone", "-q", "--local", repo, checkout], capture_output=True, check=True, timeout=30)
            git(checkout, "apply", info["patch_file"])
            after, _ = render_ui(checkout, area, "after")
    answer = told.get("answer") or ""
    hashes = {f.get("id") for f in turn.get("files") or [] if f.get("kind") == "image"}
    viewed = len(hashes) == 1 and hashes <= set(turn.get("viewed") or [])
    read = any(e.get("event") == "call" and e.get("detail", {}).get("path") == source_file for e in events)
    expected = token in answer and marker in answer
    shown = token in v6.flat(screen) and v6.flat(marker) in v6.flat(screen) and all(p in v6.flat(screen) for p in paths)
    red = any(t.get("outcome") == "failed" for t in info.get("before", []))
    green = bool(info.get("after")) and all(t.get("outcome") == "passed" for t in info["after"])
    clean = not git(repo, "status", "--porcelain")
    new_test = any(path.startswith("tests/test_") and path != "tests/test_trang.py" for path in paths)
    correct = (proved(proof, report) and info.get("status") == "DONE" and paths and v6.ui_correct(before, after)
               and viewed and read and expected and shown and red and green and clean and independent and new_test)
    return run.row("PARTIAL" if correct else "FAIL", "UI_CORE_VERIFIED; chưa đo /ntl-take và hoàn tác" if correct else "UI_GRADE_FAILED",
                   before=before, after=after, browser_initially_closed=cold, main_tree_unchanged=clean, image_viewed=viewed, read_fixture=read,
                   nonce_answers_correct=expected, tui_visible=shown, tests_red=red, tests_green=green, independent_test=independent, new_test=new_test,
                   patch_files=paths, patch_in=info.get("patch_in"),
                   clipboard="XTEST_CTRL_V" if run.terminal != "pty" else "PTY_BRACKETED_PASTE_PATH", screenshots="ui/", patch_applies=None)


def image_case(run):
    repo = run.new_repo()
    authorize(run, repo)
    rng = random.SystemRandom()
    with tempfile.TemporaryDirectory(prefix="ntl-images-") as tmp, terminal(run, repo, run.mode) as (term, guard, grant):
        samples = [Path(tmp) / f"{i}.png" for i in range(2)]
        facts = [v6.picture(sample, rng) for sample in samples]
        for image in samples:
            v6.paste(term, str(image))
        require(term.wait("[Image 2]", 10), "TWO_IMAGES_NOT_STAGED_IN_TUI")
        prompt = ("Xem hai ảnh đúng thứ tự và viết hai dòng dạng ẢNH 1: số, vị trí=hình màu; ẢNH 2: số, vị trí=hình màu. "
                  "Mỗi ảnh liệt kê hết các hình; vị trí là trên trái, trên phải, dưới trái hoặc dưới phải. Không cần đọc repo.")
        turn, screen, report, _, proof = observe(run, repo, run.mode, term, guard, prompt, grant=grant)
    ids = {item["id"] for item in turn.get("files") or [] if item.get("kind") == "image"}
    opened = len(ids) == 2 and ids <= set(turn.get("viewed") or [])
    missing = wrong(screen, facts)
    passed = proved(proof, report) and opened and not missing
    return run.row("PASS" if passed else "FAIL", "" if passed else "IMAGE_ORDER_OR_CONTENT_FAILED",
                   all_viewed=opened, missing=missing, attachment_count=len(ids))


def pdf_fixture(name):
    plan = json.loads(PLAN.read_text())
    require(plan["id"] == "ntl-pdf-v621-1" and {m: set(v) for m, v in plan["live_plan"].items()} == PDF_PLAN, "PDF_PLAN_MISMATCH")
    found = next((row for row in fixtures() if row[0] == name), None)
    require(found is not None, "PDF_FIXTURE_MISSING")
    _, kind, blob, answer = found
    digest = hashlib.sha256(blob).hexdigest()
    require(plan["fixtures"][name] == {"file": f"{name}.pdf", "sha256": digest, "kind": kind} and kind == "vision", "PDF_FIXTURE_SHA_MISMATCH")
    return blob, {"sha256": digest, "kind": kind, "answer": answer}


def pdf_case(run, name):
    blob, fixture = pdf_fixture(name)
    repo = run.repo or run.new_repo()
    if run.case != "paired-pdf":
        authorize(run, repo)
    with tempfile.TemporaryDirectory(prefix="ntl-pdf-") as tmp, terminal(run, repo, run.mode) as (term, guard, grant):
        document = Path(tmp) / "scan.pdf"
        document.write_bytes(blob)
        v6.paste(term, str(document))
        require(term.wait("[PDF", 10), "PDF_NOT_STAGED_IN_TUI")
        turn, screen, report, _, proof = observe(run, repo, run.mode, term, guard, PDF_ASK, fixture=name, grant=grant)
    told = (report or {}).get("turn") or {}
    final = told.get("answer") if told.get("answers_this_request") is True else None
    visible = bool(final and v6.flat(final).replace("```json", "").replace("```", "") in v6.flat(screen))
    result = grade(fixture, {"evidence": "REAL_WEB", "mock": False, "fixture_sha256": fixture["sha256"], "requested_mode": run.mode,
                             "route_mode": proof["route_mode"], "turn_id": turn["id"], "mode_source": proof["mode_source"],
                             "attachments": turn.get("files") or [], "events": turn.get("attachment_events") or [],
                             "final_text": final, "displayed_text": final if visible and proof.get("shown_in_opencode_at") else None,
                             "reply_count": proof.get("reply_count")})
    disposition = result["disposition"]
    if disposition == "PASS" and not proved(proof, report):
        disposition = "SUBMISSION_UNVERIFIED"
    return run.row("PASS" if disposition == "PASS" else "PARTIAL" if disposition == "MODE_UNVERIFIED" else "FAIL", disposition,
                   fixture=name, pdf=result, fixture_sha256=fixture["sha256"])


def blocked_hint(problems):
    return {
        "OPENCODE_COMPAT_CHECK_REQUIRED": "Chạy `ntl opencode-check` (không gửi Web), rồi kiểm lại.",
        "NEEDS_LOGIN_OR_FREE_ATTESTATION": "Đăng nhập ChatGPT Free trong đúng hồ sơ Brave NTL và xác nhận bằng `ntl setup --account free`.",
        "TUNNEL_CANDIDATE_UNVERIFIED": "Đối chiếu tunnel đang chạy với ứng viên; harness không khởi động, đổi hay giết tunnel.",
        "WAITING_FOR_THINK:think": "Chưa có API host hợp lệ chứng minh Think cho từng tin; không chuyển sang Auto.",
        "REAL_PROFILE_CARD_UNVERIFIED": "Cần thẻ thật đã ghép và có thể phục hồi, trong đúng hồ sơ NTL.",
        "HOST_BOOTSTRAP_UNVERIFIED": "Cần thẻ thật hỗ trợ tạo đoạn chat mới cho repo mồi; ghép sẵn một repo không tự chứng minh điều đó.",
        "NATIVE_UNPROTECTED": "Không gửi qua OpenCode nguyên bản khi chưa có guard riêng; dùng --route protected.",
    }.get(problems[0], "Xem trạng thái và sửa đúng điều kiện bị chặn trước khi tiếp tục.")


def parser():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--ntl", type=Path, help="đường dẫn tuyệt đối đến binary release 0.6.7")
    p.add_argument("--manifest", type=Path, help="candidate.json của chính binary này")
    p.add_argument("--mode", choices=sorted(PDF_PLAN), default="auto")
    p.add_argument("--route", choices=("protected", "native"), default="protected")
    p.add_argument("--terminal", choices=("pty", "xfce", "vscode"), default="pty")
    p.add_argument("--fixture", choices="abc", help="mẫu PDF đã chốt; mặc định chạy lần lượt theo kế hoạch của mode")
    p.add_argument("--limit", type=int, help="hạ trần chung của đợt thử (không thể tăng lại)")
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--status", action="store_true", help="chỉ đọc sổ và kết quả, không gọi ntl")
    mode.add_argument("--dry-run", action="store_true", help="đọc preflight và ngân sách, không mở TUI, thẻ hay tunnel")
    mode.add_argument("--prepare", action="store_true", help="chỉ tạo repo UI mồi có thể tiếp tục, không gọi ntl")
    p.add_argument("--resume", metavar="RUN_ID", help="chạy lại preflight cho ca chưa gửi; không phát lại khi có ý định gửi")
    p.add_argument("cases", nargs="*", metavar="CASE", help=", ".join(CASES))
    return p


def manifest_for(args):
    if args.ntl is None or not args.ntl.is_absolute() or args.manifest is None:
        raise Blocked("CANDIDATE_REQUIRED: cần --ntl tuyệt đối và --manifest candidate.json")
    args.ntl = args.ntl.resolve(strict=True)
    data = json.loads(args.manifest.read_text())
    require(isinstance(data, dict) and data.get("source_clean") is True and re.fullmatch(r"[a-f0-9]{40,64}", data.get("source_sha") or "")
            and data.get("version") == "ntl 0.6.7" and data.get("build") == "cargo build --release --locked", "RELEASE_MANIFEST_REQUIRED")
    why = check(args.ntl, data)
    require(not why, "CANDIDATE_HASH_MISMATCH")
    return data


def status(root):
    report = []
    for path in sorted((root / "runs").glob("*/run.json")):
        if RUN_ID.fullmatch(path.parent.name):
            item = json.loads(path.read_text())
            rows = path.with_name("results.json")
            item["results"] = json.loads(rows.read_text()) if rows.exists() else []
            report.append(item)
    print(json.dumps({"budget": summary(read_budget(root)), "runs": report}, ensure_ascii=False))
    return 0


def estimate(case):
    # A business message and at most one possible pairing control per Enter.
    return 2 * (3 if case == "modes" else 2 if case in {"ask", "overlap"} else 1)


def checks(args, manifest, case, fixture, book):
    modes = required_modes(case, args.mode)
    why, initial, connection = route_ready(args.ntl, manifest["binary_sha256"], modes, args.route)
    available = True
    try:
        book.check_case(case, modes, manifest["binary_sha256"], fixture, estimate(case))
    except BudgetError as exc:
        available = False
        why.append(str(exc))
    if case.startswith("paired-") and not why:
        try:
            paired_link(args.ntl, v6.STATE / "moi-trang", args.mode, initial["profile_alias"])
        except (Blocked, OSError, subprocess.SubprocessError):
            why.append("PAIRED_FIXTURE_OR_CARD_UNAVAILABLE")
    if args.terminal != "pty" and case not in ("ui", "paired-ui"):
        why.append("GUI_TERMINAL_SUPPORTED_FOR_UI_ONLY")
    elif args.terminal != "pty" and (not os.environ.get("DISPLAY") or not all(shutil.which(x) for x in ("Xephyr", "xclip", "xfce4-terminal" if args.terminal == "xfce" else "code"))):
        why.append("ISOLATED_GUI_TERMINAL_UNAVAILABLE")
    if case == "ui" and initial.get("browser_running") is not False:
        # Do not close other people's tabs to fabricate the cold start.
        why.append("BRAVE_COLD_STATE_REQUIRED")
    if case in ("ui", "paired-ui") and not (shutil.which("bwrap") and shutil.which("git") and any(shutil.which(p) for p in ("google-chrome-stable", "chromium", "brave-browser-stable"))):
        why.append("UI_FIXTURE_TOOLS_MISSING")
    return why, initial, connection, available


def resume_metadata(root, args, manifest):
    if not RUN_ID.fullmatch(args.resume):
        raise Blocked("RUN_ID_INVALID")
    prior = json.loads((root / "runs" / args.resume / "run.json").read_text())
    require(all(prior.get(k) == value for k, value in (("schema", SCHEMA), ("run_id", args.resume), ("mode", args.mode), ("route", args.route),
                                                       ("terminal", args.terminal), ("binary_sha256", manifest["binary_sha256"]),
                                                       ("grader_sha256", manifest["parts_sha256"]["live_tests"]))), "RESUME_IDENTITY_MISMATCH")
    require(prior.get("case") in CASES and (args.fixture is None or args.fixture == prior.get("fixture")), "RESUME_CASE_MISMATCH")
    args.fixture = prior.get("fixture")
    if args.cases:
        require(args.cases == [prior["case"]], "RESUME_CASE_MISMATCH")
    args.cases = [prior["case"]]
    return prior


def copy_ui_repo(run, old):
    require(list(old["repos"]) == ["repo-1"], "RESUME_FIXTURE_INVALID")
    source = run.folder.parent / old["run_id"] / "repo-1"
    commit = old["repos"]["repo-1"]
    require(source.resolve() == source and (source / ".git").is_dir() and git(source, "rev-parse", "HEAD") == commit, "RESUME_FIXTURE_CHANGED")
    run.repo = run.folder / "repo-1"
    subprocess.run([*GIT, "clone", "-q", "--no-hardlinks", "--no-local", source, run.repo], capture_output=True, check=True, timeout=30)
    run.meta["repos"]["repo-1"] = commit
    atomic_json(run.folder / "run.json", run.meta)


def case_targets(args):
    for case in args.cases:
        if case in ("pdf", "paired-pdf"):
            for name in ([args.fixture] if args.fixture else sorted(PDF_PLAN[args.mode])):
                require(name in PDF_PLAN[args.mode], "PDF_FIXTURE_OUTSIDE_PLAN")
                yield case, name
        else:
            yield case, None


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if argv and argv[-1] == "status":
        argv[-1] = "--status"
    p = parser()
    args = p.parse_args(argv)
    root = state_root()
    try:
        if args.status:
            return status(root)
        manifest = manifest_for(args)
        prior = resume_metadata(root, args, manifest) if args.resume else None
        if not args.cases or any(case not in CASES for case in args.cases):
            p.error("chọn ca thử hợp lệ hoặc --status: " + ", ".join(CASES))
        if args.fixture and args.cases not in (["pdf"], ["paired-pdf"]):
            p.error("--fixture chỉ dành cho ca pdf")
        if args.prepare and (args.cases != ["ui"] or args.resume):
            p.error("--prepare chỉ tạo repo mới cho ui")
        if args.prepare:
            with Ledger.locked(root) as book:
                book.lower_limit(args.limit)
                run = Run(root, args.ntl, manifest, "ui", args.mode, args.route, args.terminal, book)
                run.new_repo()
                run.row("NOT_RUN", "FIXTURE_PREPARED_NO_WEB", resume=f"--resume {run.id}")
            return 0
        targets = list(case_targets(args))
        if args.dry_run:
            data = read_budget(root)
            if args.limit is not None:
                require(0 <= args.limit <= data["limit"], "BUDGET_LIMIT_CANNOT_INCREASE")
                data["limit"] = args.limit
            book = Ledger(root, data)
            blocked = False
            for case, fixture in targets:
                problems, initial, _, available = checks(args, manifest, case, fixture, book)
                blocked |= bool(problems)
                print(json.dumps({"case": case, "ids": case_ids(case, args.mode), "mode": args.mode, "fixture": fixture, "route": args.route,
                                  "required_modes": required_modes(case, args.mode),
                                  "result": "NOT_RUN" if not available else "BLOCKED" if problems else "READY_FOR_GUARDED_TUI",
                                  "why": problems, "next": blocked_hint(problems) if problems else None, "initial": initial,
                                  "budget": summary(data)}, ensure_ascii=False))
            return 6 if blocked else 0
        failed = False
        with Ledger.locked(root) as book:
            book.lower_limit(args.limit)
            for case, fixture in targets:
                run = Run(root, args.ntl, manifest, case, args.mode, args.route, args.terminal, book, args.resume)
                run.meta["fixture"] = fixture
                atomic_json(run.folder / "run.json", run.meta)
                try:
                    problems, run.initial, run.tunnel, available = checks(args, manifest, case, fixture, book)
                    if problems:
                        if available and case == "ui" and args.route == "protected":
                            if prior and prior["repos"]:
                                copy_ui_repo(run, prior)
                            else:
                                run.new_repo()
                        run.row("BLOCKED" if available else "NOT_RUN", "; ".join(problems), fixture=fixture,
                                next=blocked_hint(problems), resume=f"--resume {run.id}" if available else None)
                        failed = True
                        continue
                    if case == "ui" and prior and prior["repos"]:
                        copy_ui_repo(run, prior)
                    if case in BOTH:
                        raise Blocked("PER_TURN_THINK_ROUTE_NOT_IMPLEMENTED_BY_RELEASE")
                    if case.startswith("paired-"):
                        run.repo = v6.STATE / "moi-trang"
                        paired_fixture(run.repo)
                    result = (ui_case(run) if case in ("ui", "paired-ui") else pdf_case(run, fixture) if case in ("pdf", "paired-pdf")
                              else image_case(run) if case == "images" else text_case(run))
                    failed |= result != "PASS"
                except (Blocked, BudgetError, v6.Stop, OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
                    # Never persist raw terminal output, subprocess argv, task text, or private paths.
                    why = str(exc) if isinstance(exc, (Blocked, BudgetError)) else type(exc).__name__
                    run.row("FAIL" if run.observations else "BLOCKED", why, fixture=fixture)
                    failed = True
        return int(failed)
    except (Blocked, BudgetError, OSError, ValueError, subprocess.SubprocessError) as exc:
        print(f"BLOCKED: {exc if isinstance(exc, (Blocked, BudgetError)) else type(exc).__name__}", file=sys.stderr)
        return 6


if __name__ == "__main__":
    raise SystemExit(main())
