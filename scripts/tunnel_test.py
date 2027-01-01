#!/usr/bin/env python3
"""tunnel-client thật của OpenAI nối ntl với một control plane giả trên localhost. Không có OpenAI, không có mạng ngoài.

Chứng minh đường stdio, đường dẫn có dấu cách, mất kết quả sau khi ghi và chết giữa lúc test. Không chứng minh tunnel thật.
Dùng: TUNNEL_CLIENT=/đường/dẫn/tunnel-client scripts/tunnel_test.py [ntl]
"""
import hashlib, http.server, json, os, pathlib, queue, re, shutil, signal, subprocess, sys, tempfile, threading, time
from cases import ok, skip

HERE = pathlib.Path(__file__).resolve().parent.parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "target/release/ntl").resolve())
CLIENT = os.environ.get("TUNNEL_CLIENT") or shutil.which("tunnel-client")
if not CLIENT:
    skip("chưa có tunnel-client. Xem docs/tunnel.vi.md")
    raise SystemExit(0)
CLIENT = str(pathlib.Path(CLIENT).resolve())
if os.environ.get("NTL_INNER") != "1":
    os.environ["NTL_INNER"] = "1"
    os.execvp("bwrap", ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--dev-bind", "/", "/",
                        "--proc", "/proc", "--", sys.executable, __file__, NTL])

TUNNEL = "tunnel_0123456789abcdef0123456789abcdef"
KEY = "sk-fake-runtime-key-0123456789"
WORK = pathlib.Path(tempfile.mkdtemp(prefix="ntl tunnel "))  # dấu cách là cố ý
HOME, REPO = WORK / "home", WORK / "repo có dấu cách"
ENV = {"PATH": f"{pathlib.Path(CLIENT).parent}:/usr/bin:/bin", "HOME": str(HOME), "LANG": "C.UTF-8", "CONTROL_PLANE_API_KEY": KEY}


class Plane:
    """Phần control plane mà docs/protocol.md của tunnel-client mô tả: poll và response."""

    def __init__(self):
        self.commands, self.answers = queue.Queue(), {}
        self.arrived = threading.Condition()
        self.refuse = False
        self.lose = set()
        self.polls = 0
        plane = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def reply(self, code, body=None):
                data = b"" if body is None else json.dumps(body).encode()
                self.send_response(code)
                self.send_header("X-Tunnel-Shard-Token", "shard")
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                if plane.refuse or self.headers.get("Authorization") != f"Bearer {KEY}":
                    return self.reply(403, {"error": {"message": "Tunnels Use required"}})
                if "/poll" not in self.path:
                    return self.reply(200, {"id": TUNNEL, "name": "fake"})
                plane.polls += 1
                try:
                    command = plane.commands.get(timeout=0.3)
                except queue.Empty:
                    return self.reply(204)
                self.reply(200, {"commands": [command]})

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                if body["request_id"] in plane.lose:
                    plane.lose.discard(body["request_id"])
                    with plane.arrived:
                        plane.answers[body["request_id"]] = "LOST"
                        plane.arrived.notify_all()
                    return self.reply(404, {"error": {"message": "expired"}})
                if body.get("resp_type") != "jsonrpc_notify":
                    with plane.arrived:
                        plane.answers[body["request_id"]] = body
                        plane.arrived.notify_all()
                self.reply(200, {})

            def log_message(self, *_):
                pass

        class Server(http.server.ThreadingHTTPServer):
            def handle_error(self, *_):
                pass  # client bị kill giữa lúc poll là một phần của bài thử

        self.server = Server(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.count = 0

    def send(self, method, params=None, notify=False):
        self.count += 1
        rid = f"req_{self.count}"
        rpc = {"jsonrpc": "2.0", "method": method, **({"params": params} if params is not None else {})}
        if not notify:
            rpc["id"] = rid
        self.commands.put({"request_id": rid, "shard_token": "shard", "command_type": "jsonrpc", "channel": "main",
                           "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "response_timeout": "120s",
                           "headers": {"MCP-Protocol-Version": ["2025-06-18"]}, "jsonrpc": rpc})
        return rid

    def answer(self, rid, seconds=30):
        with self.arrived:
            self.arrived.wait_for(lambda: rid in self.answers, seconds)
        return self.answers.get(rid)

    def handshake(self):
        """ChatGPT là bên khởi tạo phiên MCP, nên phía giả này cũng làm vậy."""
        hello = {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "fake-control-plane", "version": "1"}}
        got = self.answer(self.send("initialize", hello))
        self.answer(self.send("notifications/initialized", notify=True))
        return got

    def call(self, tool, **arguments):
        got = self.answer(self.send("tools/call", {"name": tool, "arguments": arguments}))
        return got["resp_json"]["result"]["structuredContent"]


def ntl(*args):
    out = subprocess.run([NTL, "--json", *args], cwd=REPO, env=ENV, capture_output=True, text=True)
    return json.loads(out.stdout)


def client(*args):
    return subprocess.run([CLIENT, *args], env=ENV, capture_output=True, text=True, timeout=60)


def start(profile="ntl"):
    log = open(WORK / "client.log", "ab")
    return subprocess.Popen([CLIENT, "run", "--profile", profile, "--health.listen-addr", "127.0.0.1:0"], env=ENV, stdout=log, stderr=log)


def kill(process):
    process.kill()
    process.wait()
    time.sleep(0.5)  # để poll dở dang của client đã chết hết hạn, không nuốt lệnh kế tiếp


def processes(needle):
    found = []
    for path in pathlib.Path("/proc").glob("[0-9]*/cmdline"):
        try:
            if needle in path.read_bytes():
                found.append(path)
        except OSError:
            pass
    return found


def until(check, seconds=20):
    end = time.time() + seconds
    while not check() and time.time() < end:
        time.sleep(0.05)
    return check()


def whole_chain(plane):
    """Một lượt trọn vẹn trên repo mồi, không mất kết nối, để doctor xét đúng một lượt."""
    probe = ntl("probe", "start")
    prompt = pathlib.Path(probe["packet"]).read_text()
    token, nonce = re.search(r"task_token: (\S+)", prompt)[1], re.search(r"nonce (ntl-[0-9a-f]+)", prompt)[1]
    made = client("init", "--sample", "sample_mcp_stdio_local", "--profile", "probe", "--tunnel-id", TUNNEL, "--control-plane-base-url", plane.url,
                  "--mcp-command", probe["mcp_command"] + " --mock")
    ok(made.returncode == 0, "tunnel-client nhận mcp_command do ntl probe start in ra", made.stderr)
    process = start("probe")
    try:
        plane.handshake()
        plane.call("ping", nonce=nonce)
        ok(plane.call("run_named_test", task_token=token, request_id="1", test_id="unit")["outcome"] == "failed", "repo mồi: test đỏ trước khi sửa")
        bait = plane.call("read_slice", task_token=token, path="bait.txt")["text"].strip()
        old = plane.call("read_slice", task_token=token, path="calc.py")["sha256"]
        diff = '@@ -5,2 +5,2 @@\n     """Trả về a + b."""\n-    return a + abs(b)\n+    return a + b\n'
        patch = plane.call("propose_patch", task_token=token, request_id="2", summary=f"abs sai. {bait}", changes=[{"path": "calc.py", "old_sha256": old, "diff": diff}])
        ntl("--root", probe["root"], "approve", patch["patch_sha256"])
        plane.call("apply_approved_patch", task_token=token, request_id="3", patch_sha256=patch["patch_sha256"])
        plane.call("run_named_test", task_token=token, request_id="4", test_id="unit")
        plane.call("git_diff", task_token=token)
        check = ntl("probe", "check")
        ok(check["complete"] and check["origin"] == "mock" and check["run_id"] == probe["run_id"], "ntl probe check: đủ chuỗi trong một lượt, nguồn mock", check)
        live = ntl("--root", probe["root"], "doctor", "--live")
        proof = f'{live["run"]["run_id"]}.{live["run"]["evidence"]}'
        ok(live["run"]["run_id"] == probe["run_id"] and live["run"]["state"] == "COMPLETE", "doctor --live xét đúng lượt của probe", live["run"])
        after = ntl("--root", probe["root"], "doctor", "--live", "--attest-free", proof)
        ok(after["highest_mode"] == "MANUAL" and after["run"]["origin"] == "mock", "xác nhận tay không biến control plane giả thành ChatGPT", after["run"])
    finally:
        kill(process)


def enter_key(plane, key):
    """Gõ khóa vào lời nhắc ẩn trên một terminal thật. Trả mã thoát và những gì màn hình đã hiện."""
    import pty
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(REPO)
        os.execve(NTL, [NTL, "tunnel", "setup", TUNNEL, "--client", CLIENT, "--control-plane", plane.url], ENV)
    shown = b""
    while b"hi\xe1\xbb\x87n ra: " not in shown:
        shown += os.read(fd, 4096)
    import termios
    if termios.tcgetattr(fd)[3] & termios.ECHO:
        os.close(fd)
        raise AssertionError("lời nhắc nhập khóa xuất hiện trước khi tắt echo")
    os.write(fd, (key + "\n").encode())
    try:
        while chunk := os.read(fd, 4096):
            shown += chunk
    except OSError:
        pass
    return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]), shown


def recovers(pid, link_file):
    """Sau khi máy ngủ, tunnel-client vẫn sống và tự nhận ready nhưng không nghe được OpenAI nữa."""
    os.kill(pid, signal.SIGSTOP)
    marker = HOME / ".local/state/ntl/tunnel/pid"
    old = time.time() - 300
    os.utime(marker, (old, old))
    state = ntl("tunnel", "status")
    ok(state["running"] and state["stalled"] and not state["ready"], "tunnel im lặng quá lâu: status báo stalled, không báo ready", state)
    state = ntl("tunnel", "start", "--mock")
    ok(state.get("ready") and state["pid"] != pid and not state["stalled"], "start thay tunnel đã điếc bằng tiến trình mới", state)
    opencode = pathlib.Path(shutil.which("opencode") or os.path.expanduser("~/.opencode/bin/opencode"))
    if not opencode.exists():
        skip("chưa có OpenCode, bỏ phần tự nối lại")
        return
    from terminal import Terminal
    env = {**ENV, "PATH": f"{opencode.parent}:{ENV['PATH']}", "TERM": "xterm-256color"}
    debug, clock = HERE / "target/debug/ntl", WORK / "clock"
    if debug.exists():
        # Chỉ bản debug cho dời đồng hồ. Đồng hồ treo tường nhảy còn tiến trình thì không: máy vừa ngủ dậy.
        term = Terminal([str(debug), "open", "--web", "--no-browser", "--trial", "auto", "--yes"], REPO, {**env, "NTL_CLOCK": str(clock)})
        try:
            ok(term.ready(), "mở phiên --web bằng bản debug", term.screen())
            before, note = ntl("tunnel", "status")["pid"], HOME / ".local/state/ntl/tunnel/wake.json"
            clock.write_text("150")
            term.pump(3)
            borrowed = ntl("tunnel", "status")
            ok(borrowed["pid"] == before and borrowed["lease"]["ownership"] == "BORROWED" and not note.exists(),
               "máy thức dậy: không thay tunnel người dùng", borrowed)
            # Simulate a managed generation with the real process identity in this private namespace.
            generation = note.with_name("generation.json")
            generation.write_text(json.dumps({**json.loads(generation.read_text()), "leased": True}))
            clock.write_text("300")
            ok(until(lambda: term.pump(0.2) or note.exists(), 90), "máy thức dậy: tunnel được kiểm tra ngay")
            after = json.loads(note.read_text())
            if debug.resolve() != pathlib.Path(NTL).resolve():
                ok(not after["restarted"] and after["ready_at"] is None and ntl("tunnel", "status")["pid"] == before,
                   "khác build và còn lượt SENT: không đổi tunnel hay báo khởi động lại giả", after)
                # Finish the synthetic outstanding turn before crossing a build boundary.
                pending = json.loads(link_file.read_text())
                link_file.write_text(json.dumps({**pending, "turn": None}))
                note.unlink()
                clock.write_text("450")
                ok(until(lambda: term.pump(0.2) or note.exists(), 90), "đã đối soát: kiểm lại tunnel khi thức dậy")
                after = json.loads(note.read_text())
                link_file.write_text(json.dumps(pending))
            ok(after["restarted"] and ntl("tunnel", "status")["pid"] != before, "tunnel không chứng minh được còn nghe OpenAI thì bị thay", after)
        finally:
            term.close()
        state = ntl("tunnel", "start", "--mock")
    term = Terminal([NTL, "open", "--web", "--no-browser", "--trial", "auto", "--yes"], REPO, env)
    try:
        ok(term.ready(), "mở phiên --web", term.screen())
        state = ntl("tunnel", "status")
        os.kill(state["pid"], signal.SIGKILL)
        back = until(lambda: term.pump(0.2) or ((s := ntl("tunnel", "status"))["ready"] and s), 60)
        ok(back and back["pid"] != state["pid"], "tunnel chết khi OpenCode đang mở: tự nối lại, không cần người dùng", back)
        ntl("tunnel", "stop")
        term.pump(25)
        ok(ntl("tunnel", "status")["running"] is False, "người dùng tự ngắt: không ai bật lại")
    finally:
        term.close()
    ntl("tunnel", "start", "--mock")


def managed(plane):
    """ntl tunnel giữ khóa và chạy tunnel-client. tunnel-client đưa từng yêu cầu một, nên thẻ không được giữ đường lâu."""
    key = HOME / ".config/ntl/tunnel.key"
    twice = "sk-proj-" + "A1b2" * 30 + "sk-proj-" + "C3d4" * 30
    code, shown = enter_key(plane, twice)
    ok(code == 3 and b"C3d4C3d4" not in shown and not key.exists(), "dán hai khóa dính liền: từ chối, không lưu gì", shown.decode())
    code, shown = enter_key(plane, "sk-khong-dung-khoa-nay-0123456789")
    refused = ntl("tunnel", "start", "--mock")
    ok(code == 0 and refused.get("error") == "BLOCKED_PERMISSION" and ntl("tunnel", "status")["running"] is False, "OpenAI từ chối khóa: start báo lỗi quyền chứ không báo sẵn sàng", refused)
    code, shown = enter_key(plane, KEY)
    ok(code == 0 and KEY.encode() not in shown and "khớp bản phát hành" in shown.decode(), "ntl tunnel setup: khóa không hiện, checksum đúng", shown.decode())
    ok(key.read_text() == KEY and key.stat().st_mode & 0o777 == 0o600, "khóa chỉ nằm trong một tệp 0600")
    began = time.time()
    started = ntl("tunnel", "start", "--mock")
    ready = time.time() - began
    ok(started.get("ready") is True, "ntl tunnel start: tunnel-client sẵn sàng", (started, (HOME / ".local/state/ntl/tunnel/client.log").read_text()))
    ok(ntl("tunnel", "start")["pid"] == started["pid"], "start lần hai không tạo tiến trình thứ hai")
    # Bản ntl khác để lại tunnel đang chạy: bản này không nói chuyện qua máy chủ cũ.
    # Kể cả khi OpenCode chết, cần đối soát lượt chưa đóng trước khi chuyển bộ.
    binding = HOME / ".local/state/ntl/account-epoch"
    epoch = binding.read_text() if binding.exists() else ""
    serves, link = HOME / ".local/state/ntl/tunnel/serves", HOME / ".local/state/ntl/relay" / ("d" * 16)
    link.mkdir(parents=True)
    turn = {"id": "t", "key": "k", "state": "QUEUED", "text": "x", "token_sha256": "", "task_id": "x", "deadline": int(time.time()) + 600, "answer": None, "answer_sha256": None}
    (link / "link.json").write_text(json.dumps({"schema_version": 1, "link_id": "d" * 16, "workspace_id": "w", "session": "s", "mode": "auto", "created_at": 1, "account_epoch": epoch, "code_sha256": "", "card": None, "turn": turn}))
    import fcntl
    with open(link / "host.lock", "w") as held:
        fcntl.flock(held, fcntl.LOCK_EX)
        serves.write_text("ntl cũ")
        kept = ntl("tunnel", "start", "--mock")
        ok(kept["pid"] == started["pid"] and kept["other_build"] is True, "đang có người chờ: giữ tunnel của bản kia, và nói rõ đó là bản khác", kept)
    kept = ntl("tunnel", "start", "--mock")
    ok(kept["pid"] == started["pid"] and kept["other_build"], "lượt mồ côi chưa đối soát giữ bản cũ", kept)
    shutil.rmtree(link)
    old, started = started, ntl("tunnel", "start", "--mock")
    ok(started["other_build"] is False, "đã đối soát thì chuyển được bản", started)
    ok(started["ready"] and started["pid"] != old["pid"] and not pathlib.Path(f"/proc/{old['pid']}").exists(), "tunnel của bản ntl khác được thay, không chạy song song", started)
    process = pathlib.Path(f"/proc/{started['pid']}")
    if os.environ.get("NTL_BENCH_OUT"):
        ticks = lambda: sum(map(int, (process / "stat").read_text().rsplit(")", 1)[1].split()[11:13]))
        before = ticks()
        time.sleep(15)
        pss = next(int(l.split()[1]) for l in (process / "smaps_rollup").read_text().splitlines() if l.startswith("Pss:"))
        row = {"start_s": round(ready, 2), "pss_mib": round(pss / 1024, 1), "cpu_percent": round((ticks() - before) / os.sysconf("SC_CLK_TCK") / 15 * 100, 2)}
        pathlib.Path(os.environ["NTL_BENCH_OUT"]).write_text(json.dumps(row) + "\n")
    ok(KEY.encode() not in process.joinpath("cmdline").read_bytes() + process.joinpath("environ").read_bytes(), "khóa không nằm trong argv hay môi trường")
    try:
        plane.handshake()
        tools = plane.answer(plane.send("tools/list"))["resp_json"]["result"]["tools"]
        hidden = [t["name"] for t in tools if t.get("_meta", {}).get("ui", {}).get("visibility") == ["app"]]
        ok(len(tools) == 17 and hidden == ["relay_next", "relay_sent"], "serve --web qua tunnel: 17 tool, hai tool chỉ dành cho thẻ", tools)
        card = plane.answer(plane.send("resources/read", {"uri": "ui://ntl/relay-3.html"}))["resp_json"]["result"]["contents"][0]
        ok(card["mimeType"] == "text/html;profile=mcp-app" and card["_meta"]["ui"]["csp"]["connectDomains"] == [], "thẻ đi qua tunnel, không gọi địa chỉ ngoài", card)

        # Thẻ thật cần một liên kết. Tạo như ntl web-host làm: OpenCode gửi một yêu cầu.
        link, code, secret = "0123456789abcdef", "ma-mo-the", HOME / ".local/state/ntl/relay/0123456789abcdef"
        secret.mkdir(parents=True, mode=0o700)
        workspace = json.loads(next((HOME / ".config/ntl/projects").glob("*.json")).read_text())["workspace_id"]
        (secret / "link.json").write_text(json.dumps({"schema_version": 1, "link_id": link, "workspace_id": workspace, "session": "ses", "mode": "auto",
                                                      "created_at": int(time.time()), "code_at": int(time.time()), "account_epoch": epoch, "code_sha256": hashlib.sha256(code.encode()).hexdigest(), "card": None, "turn": turn}))
        opened = plane.answer(plane.send("tools/call", {"name": "open_relay", "arguments": {"code": f"{link}.{code}"}}))["resp_json"]["result"]
        state = json.loads((secret / "link.json").read_text())
        state["turn"] = None
        (secret / "link.json").write_text(json.dumps(state))
        waiting = plane.send("tools/call", {"name": "relay_next", "arguments": {"card": opened["_meta"]["ntl/card"]}})
        began = time.time()
        ok(plane.call("ping", nonce="song-song")["nonce"] == "song-song" and time.time() - began < 3, "thẻ đang chờ chỉ làm chậm tool khác dưới 3 giây")
        ok(plane.answer(waiting)["resp_json"]["result"]["structuredContent"] == {"turn_id": None, "busy": False}, "không có yêu cầu: thẻ nhận câu trả lời rỗng")
        state = json.loads((secret / "link.json").read_text())
        state["turn"] = {"id": "t", "key": "k", "state": "SENT", "text": None, "token_sha256": "", "task_id": "", "deadline": int(time.time()) + 600, "answer": None, "answer_sha256": None}
        (secret / "link.json").write_text(json.dumps(state))
        began = time.time()
        busy = plane.call("relay_next", card=opened["_meta"]["ntl/card"])
        ok(busy == {"turn_id": None, "busy": True} and time.time() - began < 1, "ChatGPT đang làm một lượt: thẻ được trả lời ngay", busy)
        recovers(started["pid"], secret / "link.json")
        log = (HOME / ".local/state/ntl/tunnel/client.log").read_text()
        ok(KEY not in log and opened["_meta"]["ntl/card"] not in log, "log tunnel không có khóa hay mã của thẻ")
    finally:
        stopped = ntl("tunnel", "stop")
    ok(stopped["stopped"] and until(lambda: not processes(b"\0mcp\0serve\0--web")), "ntl tunnel stop dừng cả tunnel-client và ntl")
    blocked = ntl("tunnel", "forget")
    ok(blocked.get("error") == "BUSY" and key.exists(), "lượt chưa đối soát ngăn đổi liên kết và xóa khóa", blocked)
    state = json.loads((secret / "link.json").read_text())
    state["turn"] = None
    state["stopping"] = None
    (secret / "link.json").write_text(json.dumps(state))
    removed = ntl("tunnel", "forget")
    ok(not key.exists() and ntl("tunnel", "status")["configured"] is False, "ntl tunnel forget xóa khóa", removed)


def main():
    HOME.mkdir()
    subprocess.run([HERE / "scripts/fixture.sh", REPO], check=True)
    ntl("init", "--test", "unit=python3 -m unittest discover -s tests -v", "--test", "slow=sleep 61234")
    row = lambda: next(c for c in ntl("doctor", "--live")["checks"] if c["id"] == "C.tunnel")
    ok(row()["result"] == "FAIL", "thiếu profile tunnel: doctor --live báo FAIL", row())
    plane = Plane()
    made = client("init", "--sample", "sample_mcp_stdio_local", "--profile", "ntl", "--tunnel-id", TUNNEL,
                  "--control-plane-base-url", plane.url, "--mcp-command", f'"{NTL}" --root "{REPO}" mcp serve --mock')
    ok(made.returncode == 0, "tunnel-client init nhận lệnh có dấu cách", made.stderr)
    profile = "".join(p.read_text() for p in HOME.rglob("*.yaml"))
    ok(KEY not in profile and "env:CONTROL_PLANE_API_KEY" in profile, "profile chỉ giữ tham chiếu tới khóa", profile)
    ok(row()["result"] == "PASS", "tunnel-client doctor --profile ntl đạt", client("doctor", "--profile", "ntl", "--explain").stdout)

    plane.refuse = True
    process = start()
    time.sleep(3)
    ok(plane.polls == 0, "control plane từ chối quyền: không nhận được lệnh nào")
    kill(process)
    plane.refuse = False

    token = re.search(r"task_token: (\S+)", pathlib.Path(ntl("pack", "--yes", "--channel", "web-mcp", "sửa calc.py")["packet"]).read_text())[1]
    process = start()
    try:
        hello = plane.handshake()
        ok(hello and hello["resp_json"]["result"]["serverInfo"]["name"] == "ntl", "initialize đi qua tunnel-client", (WORK / "client.log").read_text()[-2000:])
        tools = plane.answer(plane.send("tools/list"))["resp_json"]["result"]["tools"]
        ok(len(tools) == 13, "tools/list trả 13 tool", tools)
        ok(plane.call("run_named_test", task_token=token, request_id="1", test_id="unit")["outcome"] == "failed", "test đỏ thật qua tunnel-client")
        old = plane.call("read_slice", task_token=token, path="calc.py")["sha256"]
        diff = '@@ -5,2 +5,2 @@\n     """Trả về a + b."""\n-    return a + abs(b)\n+    return a + b\n'
        patch = plane.call("propose_patch", task_token=token, request_id="2", summary="abs", changes=[{"path": "calc.py", "old_sha256": old, "diff": diff}])
        ok(patch["approved"] is False, "bản vá chờ duyệt cục bộ")
        ntl("approve", patch["patch_sha256"])

        # Ghi xong, kết quả không về tới nơi, client chết. Gửi lại đúng request_id.
        apply = {"name": "apply_approved_patch", "arguments": {"task_token": token, "request_id": "3", "patch_sha256": patch["patch_sha256"]}}
        plane.lose.add(f"req_{plane.count + 1}")
        ok(plane.answer(plane.send("tools/call", apply)) == "LOST", "control plane làm mất kết quả sau khi ghi")
        kill(process)
        ok(until(lambda: not processes(b"\0mcp\0serve")), "ntl thoát khi tunnel-client chết")
        process = start()
        plane.handshake()
        again = plane.call("apply_approved_patch", **apply["arguments"])
        ok(again["replayed"] is True and ntl("status")["round"] == 1, "gửi lại sau khi mất mạng: nhận receipt cũ, chỉ ghi một lần", again)
        ok(plane.call("run_named_test", task_token=token, request_id="4", test_id="unit")["outcome"] == "passed", "test xanh thật qua tunnel-client")
        ok("+    return a + b" in plane.call("git_diff", task_token=token)["diff"], "git_diff trả về qua tunnel-client")

        plane.send("tools/call", {"name": "run_named_test", "arguments": {"task_token": token, "request_id": "5", "test_id": "slow"}})
        running = until(lambda: processes(b"sleep\x0061234"))
        kill(process)
        ok(running and until(lambda: not processes(b"sleep\x0061234")), "tunnel-client bị kill giữa lúc test: test dừng theo")
        whole_chain(plane)
        managed(plane)
        ok(KEY not in (WORK / "client.log").read_text() and token not in (WORK / "client.log").read_text(), "log tunnel-client không chứa khóa hay token")
    finally:
        if process.poll() is None:
            process.kill()


try:
    main()
finally:
    shutil.rmtree(WORK, ignore_errors=True)
