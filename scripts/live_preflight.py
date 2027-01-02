"""Read-only V6.2.2 preflight; availability, dispatch and real delivery are distinct."""
import hashlib
import os
import pathlib
import shlex
import subprocess
import time

from live_v61 import ntl
from candidate import sha

MODES = {"auto", "think"}
MODE_PROOF = {"HOST_CONFIRMED_FOR_TURN", "UI_OBSERVED_FOR_TURN", "USER_CONFIRMED_FOR_TURN"}
MAX_POLL_AGE = 180


def alias(value):
    return hashlib.sha256(str(value).encode()).hexdigest()[:16]


def mode_issues(rows, required, now=None):
    if not required or not set(required) <= MODES:
        return ["INVALID_REQUIRED_MODE"]
    if not isinstance(rows, list) or not rows:
        return ["MODE_LIST_EMPTY_OR_INVALID"]
    known = {}
    for row in rows:
        if not isinstance(row, dict) or row.get("mode") not in MODES or row["mode"] in known:
            return ["MODE_LIST_INVALID_ID"]
        known[row["mode"]] = row
    issues = []
    now = time.time() if now is None else now
    for mode in required:
        row = known.get(mode)
        if row is None:
            issues.append(f"MODE_MISSING:{mode}")
            continue
        offered = row.get("in_models")
        if (type(offered) is not bool or row.get("manual") not in {"AVAILABLE", "MODE_UNAVAILABLE"}
                or row.get("account_access") not in {"available", "unavailable", "unknown"}):
            issues.append(f"MODE_STATE_UNKNOWN:{mode}")
            continue
        if row["manual"] == "MODE_UNAVAILABLE" or row["account_access"] == "unavailable":
            issues.append(f"MODE_UNAVAILABLE:{mode}")
            continue
        if mode == "auto" and row.get("dispatch") == "AUTO_DEFAULT_REQUESTED":
            # `ntl go auto` explicitly requests the host default, even without historical /models proof.
            continue
        expiry = row.get("mode_expires_at")
        if type(expiry) is int and expiry <= now:
            issues.append(f"MODE_EXPIRED:{mode}")
        elif not offered:
            issues.append(f"MODE_NOT_OFFERED:{mode}")
        if mode == "think" and row.get("dispatch") != "PER_TURN_PROOF_REQUIRED":
            issues.append("WAITING_FOR_THINK:think")
        elif mode == "auto":
            issues.append("DISPATCH_STATE_UNKNOWN:auto")
    return issues


def proc_identity(path):
    # Split after the command name: it can contain blanks and parentheses.
    fields = (path / "stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[1]), int(fields[19])  # PPID and starttime


def proc_args(path):
    return [os.fsdecode(part) for part in (path / "cmdline").read_bytes().rstrip(b"\0").split(b"\0")]


def tunnel_identity(tunnel, binary, digest, proc=pathlib.Path("/proc")):
    pid = tunnel.get("pid")
    polled, answers = tunnel.get("polled_at"), tunnel.get("openai_answers")
    now = time.time()
    if (type(pid) is not int or pid <= 0 or tunnel.get("ready") is not True or tunnel.get("configured") is not True
            or tunnel.get("other_build") is not False or tunnel.get("stalled") is not False or type(polled) is not int
            or not -5 <= now - polled <= MAX_POLL_AGE or not isinstance(answers, list)
            or not any(type(code) is int and 200 <= code < 300 for code in answers)):
        return None
    try:
        path = proc / str(pid)
        _, started = proc_identity(path)
        args = proc_args(path)
        definition = args[args.index("--mcp.command") + 1]
        if (args.count("--mcp.command") != 1 or any(arg.startswith("--control-plane.base-url") for arg in args)
                or shlex.split(definition) != [str(binary), "mcp", "serve", "--web"] or sha(binary) != digest):
            return None
        return pid, started
    except (OSError, ValueError, IndexError):
        return None


def mcp_children(tunnel, proc=pathlib.Path("/proc")):
    """Return actual executable hashes only for MCP descendants of this tunnel generation."""
    root, start = tunnel
    try:
        if proc_identity(proc / str(root))[1] != start:
            return set()
    except (OSError, ValueError, IndexError):
        return set()
    processes = {}
    for path in proc.glob("[0-9]*"):
        try:
            processes[int(path.name)] = proc_identity(path)[0]
        except (OSError, IndexError, ValueError):
            continue
    children = set()
    for pid in processes:
        parent = processes.get(pid)
        ancestors = {pid}
        while parent and parent != root and parent != 1 and parent not in ancestors:
            # During the snapshot parent processes may exit and get reparented.
            ancestors.add(parent)
            parent = processes.get(parent)
        if parent != root:
            continue
        path = proc / str(pid)
        try:
            argv = proc_args(path)
            if argv[1:4] != ["mcp", "serve", "--web"]:
                continue
            value = sha(path / "exe") if argv[1:] == ["mcp", "serve", "--web"] else "NON_REAL_MCP"
            children.add(value)
        except OSError:
            continue
    # A single matching process is useful even if the client uses several MCP subprocesses.
    return children


def route_ready(binary, digest, modes, route, *, call=ntl, identity=tunnel_identity, children=mcp_children):
    if route != "protected":
        return ["NATIVE_UNPROTECTED"], {}, None
    problems = []
    if any(k.startswith("NTL_TEST_") or k in {"NTL_SECRET_TOOL", "NTL_HOST_FIXTURE"} for k in os.environ):
        problems.append("ENVIRONMENT_TEST_OVERRIDE")
    try:
        browser = call(binary, "browser", "status")
        tunnel = call(binary, "tunnel", "status")
        report = call(binary, "modes")
        guard = call(binary, "opencode-status")
    except (OSError, ValueError, subprocess.SubprocessError):
        return ["READ_ONLY_STATUS_UNAVAILABLE"], {}, None
    if not all(isinstance(value, dict) and "error" not in value for value in (browser, tunnel, report, guard)):
        return ["READ_ONLY_STATUS_UNAVAILABLE"], {}, None
    problems.extend(mode_issues(report.get("modes"), modes))
    if browser.get("login") != "USER_CONFIRMED" or browser.get("account") != "free":
        problems.append("NEEDS_LOGIN_OR_FREE_ATTESTATION")
    if not browser.get("profile") or browser.get("confirmed_by") != "user_observed":
        problems.append("PROFILE_UNVERIFIED")
    if browser.get("custom_mcp") != "tunnel":
        problems.append("CUSTOM_MCP_UNVERIFIED")
    connection = identity(tunnel, binary, digest)
    served = children(connection) if connection else set()
    if connection is None or served - {digest}:
        problems.append("TUNNEL_CANDIDATE_UNVERIFIED")
    if guard.get("status") != "READY" or not isinstance(guard.get("last_check"), dict):
        problems.append("OPENCODE_COMPAT_CHECK_REQUIRED")
    # A saved bound card is enough to attempt a cold start, not proof of a live send.
    links = report.get("relay")
    if not isinstance(links, list) or not all(isinstance(l, dict) for l in links):
        problems.append("HOST_STATUS_INVALID")
        links = []
    cards = [l for l in links if l.get("mock") is False and l.get("conversation_bound") is True
             and (l.get("card") == "open" or l.get("chat_saved") is True)]
    aliases = {l["profile_alias"] for l in cards if isinstance(l.get("profile_alias"), str) and l["profile_alias"]}
    if not cards or len(aliases) != 1 or any(l.get("profile_alias") not in aliases for l in cards):
        problems.append("REAL_PROFILE_CARD_UNVERIFIED")
    elif not any(l.get("can_begin_chat") is True for l in cards):
        problems.append("HOST_BOOTSTRAP_UNVERIFIED")
    if any(l.get("pending") is True for l in links):
        problems.append("PROFILE_BUSY_OR_DELIVERY_UNKNOWN")
    elif any(type(l.get("pending")) is not bool for l in links):
        problems.append("PROFILE_PENDING_STATE_UNVERIFIED")
    state = {"profile_alias": alias(next(iter(aliases))) if len(aliases) == 1 else None,
             "browser_running": browser.get("running"), "account_source": browser.get("confirmed_by"),
             "account": browser.get("account"), "login": browser.get("login"), "custom_mcp": browser.get("custom_mcp"),
             "tunnel_ready": tunnel.get("ready"), "served_sha256": digest if digest in served else None,
             "mcp_candidate_transport": connection is not None, "guard_status": guard.get("status"),
             "automatic_bootstrap_candidate": any(l.get("can_begin_chat") is True for l in cards),
             "repo_permission": "CHECKED_AGAIN_BEFORE_ENTER_FOR_EXACT_SYNTHETIC_REPO",
             "mode_status": {m: [{k: row.get(k) for k in ("in_models", "dispatch", "manual", "account_access", "mode_expires_at")}
                                  for row in report.get("modes") or [] if isinstance(row, dict) and row.get("mode") == m] for m in modes}
                            if isinstance(report.get("modes"), list) else {}}
    return problems, state, connection


def launched_guard(before, current):
    return (isinstance(current, dict) and bool(current.get("attempt_id")) and current["attempt_id"] != before
            and current.get("stage") == "launched" and current.get("mode") == "web_free"
            and current.get("isolation") == "loopback_only" and current.get("provider_ids") == ["ntl-web"]
            and current.get("fallback") is False and isinstance(current.get("opencode_version"), str))


def dispatched(link, turn, mode, profile_alias):
    facts = link.get("mode_facts") or {}
    source = facts.get("mode_source")
    posted = facts.get("send_path") == "UI_MESSAGE_ACTIVE" and facts.get("send_receipt") == "accepted"
    pulled = (facts.get("send_path") == "MCP_PAIR_CONFIRM" and mode == "auto" and link.get("pairing_receipt") == "CARD_OPENED"
              and facts.get("send_receipt") is None and facts.get("delivery_state") == turn.get("state") == "ANSWERED"
              and [s[0] for s in turn.get("trail", [])] in (["QUEUED", "DELIVERED", "DELIVERY_UNKNOWN", "ANSWERED"],
                                                           ["QUEUED", "DELIVERED", "DELIVERY_UNKNOWN", "STARTED", "ANSWERED"]))
    correct = (link.get("mock") is False and link.get("conversation_bound") is True and link.get("profile_alias")
               and alias(link["profile_alias"]) == profile_alias and link.get("mode") == mode
               and facts.get("requested_mode") == facts.get("route_mode") == mode and facts.get("turn_id") == turn.get("id")
               and facts.get("link_generation") == link.get("link_generation") and (posted or pulled)
               and type(facts.get("observation_time")) is int
               and (source in MODE_PROOF and facts.get("observed_mode") == mode
                    or mode == "auto" and source == "UNKNOWN" and facts.get("state_at_dispatch") == "AUTO_DEFAULT_REQUESTED"))
    return bool(correct)
