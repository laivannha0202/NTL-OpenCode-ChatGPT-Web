#!/usr/bin/env python3
"""Nhiều phiên chạy lâu, có sự cố, không có ChatGPT: đếm yêu cầu mất, trùng, lạc phiên và đo độ trễ, RAM, tệp mở.

  soak.py /đường/dẫn/ntl [--minutes 60] [--sessions 8] [--projects 4] [--out ket-qua.json]

ntl thật ở cả hai đầu: `ntl web-host` nhận đúng thứ OpenCode gửi, `ntl mcp serve --web --mock` đứng sau tunnel. Thẻ và GPT là script. Mỗi
phiên hỏi liên tục, mỗi câu mang một mã ngẫu nhiên phải quay về đúng phiên đó. Sự cố xoay vòng: máy chủ MCP bị giết, mọi tiến trình đứng hình
20 giây như khi máy ngủ, OpenCode bị giết giữa lượt rồi hỏi lại, GPT nộp bài lúc OpenCode đã tắt. Bằng chứng loại MOCK: không nói gì về
ChatGPT thật.
"""
import argparse, collections, hashlib, json, os, pathlib, queue, random, re, secrets, shutil, signal, subprocess, sys, tempfile, threading, time

OPENCODE = r'''
import http.client, json, os, sys
ask = json.loads(sys.argv[1])
s = json.loads(os.environ["OPENCODE_CONFIG_CONTENT"])["providers"]["ntl-web"]["settings"]
c = http.client.HTTPConnection("127.0.0.1", int(s["baseURL"].split(":")[2].split("/")[0]), timeout=120)
c.request("POST", "/v1/chat/completions", json.dumps({"model": ask["model"], "tools": [{}], "messages": [{"role": "user", "content": ask["text"]}]}),
          {"Authorization": "Bearer " + s["apiKey"], "x-opencode-session": ask["session"], "traceparent": "00-" + ask["trace"] + "-0123456789abcdef-01"})
response = c.getresponse()
if response.status != 200:
    print("HTTP", response.status, json.loads(response.read())["error"]["code"])
for line in response:
    if line.startswith(b"data: {"):
        sys.stdout.write(json.loads(line[6:])["choices"][0]["delta"].get("content", "")); sys.stdout.flush()
'''
CONFIG = json.dumps({"providers": {"ntl-web": {"models": {"auto": {}, "think": {}}, "settings": {}}}})


class Server:
    def __init__(self, soak):
        self.soak, self.lock, self.count, self.waiting = soak, threading.Lock(), 0, {}
        self.p = None
        self.start()

    def start(self):
        self.p = subprocess.Popen([self.soak.ntl, "mcp", "serve", "--web", "--mock"], cwd=self.soak.work, env=self.soak.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        threading.Thread(target=self.read, args=(self.p,), daemon=True).start()
        self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "soak", "version": "1"}})

    def read(self, process):
        for line in process.stdout:
            message = json.loads(line)
            if mine := self.waiting.pop(message["id"], None):
                mine.put(message)
        for number in list(self.waiting):
            if mine := self.waiting.pop(number, None):
                mine.put(None)

    def ask(self, method, params, wait=60):
        with self.lock:
            self.count += 1
            mine = self.waiting[self.count] = queue.Queue()
            try:
                self.p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": self.count, "method": method, "params": params}) + "\n").encode())
                self.p.stdin.flush()
            except OSError:
                mine.put(None)
        try:
            return mine.get(timeout=wait)
        except queue.Empty:
            return None

    def call(self, tool, wait=60, **arguments):
        """None: đường truyền mất. Lỗi của tool: {"error": …}."""
        answer = self.ask("tools/call", {"name": tool, "arguments": arguments}, wait)
        if answer is None or "result" not in answer:
            return None
        result = answer["result"]
        return {"error": result["structuredContent"]} if result.get("isError") else result

    def restart(self):
        with self.lock:
            self.p.kill()
            self.p.wait()
        time.sleep(1)
        self.start()

    def usage(self):
        proc = pathlib.Path(f"/proc/{self.p.pid}")
        return {"rss_mib": round(int(re.search(r"VmRSS:\s+(\d+)", (proc / "status").read_text())[1]) / 1024, 1), "fds": len(list((proc / "fd").iterdir()))}


class Session(threading.Thread):
    def __init__(self, soak, number, repo):
        super().__init__(daemon=True)
        # Cứ hai luồng dùng chung một phiên OpenCode, một Auto một Think: lạc sang chế độ kia cũng là lạc phiên.
        self.soak, self.name, self.repo, self.card, self.got = soak, f"phien-{number}", repo, None, collections.Counter()
        self.session, self.mode = f"chung-{number // 2}", ("auto", "think")[number % 2]
        self.hold = threading.Event()  # GPT chờ tới khi OpenCode đã bị giết
        self.hold.set()
        self.sent = threading.Event()

    def host(self, text, trace):
        argv = ["bwrap", "--unshare-net", "--die-with-parent", "--dev-bind", "/", "/", "--", self.soak.ntl, "web-host", "--", sys.executable, "-c", OPENCODE, json.dumps({"session": self.session, "model": self.mode, "text": text, "trace": trace})]
        return subprocess.Popen(argv, cwd=self.repo, env={**self.soak.env, "OPENCODE_CONFIG_CONTENT": CONFIG}, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)

    def gpt(self):
        """Thẻ và ChatGPT của phiên này. Thẻ hỏi, gửi tin, báo đã gửi; GPT làm rồi nộp, nộp lại nếu đường truyền mất."""
        while not self.soak.closed.is_set():
            got = self.soak.server.call("relay_next", card=self.card)
            if got is None or "error" in got:
                time.sleep(1)
                continue
            message = got["structuredContent"].get("text")
            if not message:
                time.sleep(0.2 if got["structuredContent"].get("busy") else 0.05)
                continue
            # Previous goals and replies also contain nonces. Read only the current request block.
            nonce = re.search(r"(?m)^YÊU CẦU\nTrả lời ma-([0-9a-f]{16})$", message)[1]
            turn_token = re.search(r"turn_token (\S+)", message)[1]
            self.got[nonce] += 1
            self.soak.server.call("relay_sent", card=self.card, turn_id=got["structuredContent"]["turn_id"], outcome="accepted")
            self.sent.set()
            time.sleep(random.uniform(0.2, 1.0))
            self.hold.wait(60)
            for _ in range(30):
                answer = self.soak.server.call("submit_reply", turn_token=turn_token, text=f"{self.name} tra-loi-{nonce}")
                if answer is not None:
                    break
                time.sleep(0.5)

    def turn(self, fault):
        nonce, trace = secrets.token_hex(8), secrets.token_hex(16)
        self.sent.clear()
        old = None
        began = time.time()
        host = self.host(f"Trả lời ma-{nonce}", trace)
        if fault in ("giết OpenCode", "nộp khi OpenCode tắt"):
            self.hold.clear()
            self.sent.wait(90)
            host.kill()
            host.wait()
            if fault == "nộp khi OpenCode tắt":
                self.hold.set()
                time.sleep(3)
            if fault == "giết OpenCode":
                # Người dùng mở lại và hỏi câu khác khi GPT còn dở câu cũ. Câu cũ đã gửi đúng một lần, không được gửi nữa.
                old, nonce, trace = nonce, secrets.token_hex(8), secrets.token_hex(16)
            host = self.host(f"Trả lời ma-{nonce}", trace)
            time.sleep(0.5)
            self.hold.set()
        try:
            shown = host.communicate(timeout=240)[0]
        except subprocess.TimeoutExpired:
            host.kill()
            shown = host.communicate()[0]
        self.soak.record(self, nonce, shown, time.time() - began, fault, self.got[old] if old else 1)

    def run(self):
        number = 0
        while not self.soak.over.is_set():
            number += 1
            self.turn({7: "giết OpenCode", 11: "nộp khi OpenCode tắt"}.get(number % 12, None))
            time.sleep(random.uniform(1, 6))


class Soak:
    def __init__(self, binary, sessions, projects):
        self.ntl, self.work = str(pathlib.Path(binary).resolve()), pathlib.Path(tempfile.mkdtemp(prefix="ntl-soak-"))
        self.env = {"PATH": "/usr/bin:/bin", "HOME": str(self.work / "home"), "LANG": "C.UTF-8"}
        (self.work / "home").mkdir()
        self.over, self.closed = threading.Event(), threading.Event()
        self.lock, self.rows, self.faults, self.disturbed = threading.Lock(), [], collections.Counter(), []
        repos = []
        for n in range(projects):
            repo = self.work / f"du-an-{n}"
            repo.mkdir()
            (repo / "a.txt").write_text("một\n")
            for args in (["init", "-q", "-b", "main"], ["add", "-A"], ["-c", "user.name=n", "-c", "user.email=n@localhost", "commit", "-qm", "base"]):
                subprocess.run(["git", *args], cwd=repo, check=True, env=self.env)
            self.run("init", "--write", "auto", "--test", "unit=true", cwd=repo)
            file = self.work / "home/.config/ntl/projects" / (hashlib.sha256(str(repo.resolve()).encode()).hexdigest()[:16] + ".json")
            file.write_text(json.dumps({**json.loads(file.read_text()), "share_acknowledged": True}))
            repos.append(repo)
        self.server = Server(self)
        self.sessions = [Session(self, n, repos[n // 2 % projects]) for n in range(sessions)]

    def run(self, *args, cwd=None):
        out = subprocess.run([self.ntl, "--json", *args], cwd=cwd or self.work, env=self.env, capture_output=True, text=True, stdin=subprocess.DEVNULL)
        return json.loads(out.stdout)

    def pair(self, session):
        """Câu đầu tiên xin ghép. Mã lấy từ trạng thái của ntl, như cửa sổ điền sẵn."""
        nonce = secrets.token_hex(8)
        host = session.host(f"Trả lời ma-{nonce}", secrets.token_hex(16))
        for _ in range(600):
            links = [json.loads(p.read_text()) for p in (self.work / "home/.local/state/ntl/relay").glob("*/link.json")]
            if code := next((l["invite"] for l in links if (l["session"], l["mode"]) == (session.session, session.mode) and l.get("invite")), None):
                break
            time.sleep(0.05)
        opened = self.server.call("open_relay", code=code)
        if not opened or "error" in opened:
            raise SystemExit(f"FAIL {session.name}: open_relay {opened}")
        session.card = opened["_meta"]["ntl/card"]
        threading.Thread(target=session.gpt, daemon=True).start()
        shown = host.communicate(timeout=120)[0]
        self.record(session, nonce, shown, 0, "ghép")

    def record(self, session, nonce, shown, seconds, fault, before=1):
        own = shown.count(f"{session.name} tra-loi-{nonce}")
        foreign = [m for m in re.findall(r"tra-loi-([0-9a-f]{16})", shown) if m != nonce]
        with self.lock:
            hit = fault or ("sự cố chung" if any(a - seconds <= time.time() - seconds <= b or a <= time.time() - seconds <= b or time.time() - seconds <= a <= time.time() for a, b in self.disturbed) else None)
            self.rows.append({"session": session.name, "nonce": nonce, "answers": own, "foreign": len(foreign), "messages": session.got[nonce], "prior_messages": before, "s": round(seconds, 2), "fault": hit})
            if own != 1 or foreign or self.rows[-1]["messages"] != 1:
                print("LỆCH", self.rows[-1], shown[-300:].replace("\n", " | "), flush=True)

    def disturb(self, kind):
        began = time.time()
        with self.lock:
            self.disturbed.append((began, began + 40))
        self.faults[kind] += 1
        if kind == "MCP bị giết":
            self.server.restart()
        else:
            # Chỉ những tiến trình ntl của chính lần chạy này.
            mine = [int(p.name) for p in pathlib.Path("/proc").glob("[0-9]*") if self.owns(p)]
            for pid in mine:
                self.signal(pid, signal.SIGSTOP)
            time.sleep(20)
            for pid in mine:
                self.signal(pid, signal.SIGCONT)

    def owns(self, process):
        try:
            return b"ntl-soak-" in (process / "environ").read_bytes() and (process / "exe").resolve() == pathlib.Path(self.ntl)
        except OSError:
            return False

    @staticmethod
    def signal(pid, sig):
        try:
            os.kill(pid, sig)
        except ProcessLookupError:
            pass


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("ntl")
    parser.add_argument("--minutes", type=float, default=60)
    parser.add_argument("--sessions", type=int, default=8)
    parser.add_argument("--projects", type=int, default=4)
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    soak = Soak(args.ntl, args.sessions, args.projects)
    for session in soak.sessions:
        soak.pair(session)
    first, began = soak.server.usage(), time.time()
    for session in soak.sessions:
        session.start()
    kinds, usage = ["MCP bị giết", "đứng hình 20 giây"], []
    end, nth = began + args.minutes * 60, 0
    while time.time() < end:
        time.sleep(min(60, max(1, end - time.time())))
        usage.append(soak.server.usage())
        if time.time() < end - 60:
            soak.disturb(kinds[nth % 2])
            nth += 1
    soak.over.set()
    for session in soak.sessions:
        session.join(300)
    # Các thẻ sống tới khi câu cuối cùng được trả lời.
    soak.closed.set()
    calm = sorted(r["s"] for r in soak.rows if not r["fault"])
    at = lambda q: calm[min(len(calm) - 1, int(len(calm) * q))] if calm else None
    bad = [r for r in soak.rows if r["answers"] != 1 or r["foreign"] or r["messages"] != 1 or r["prior_messages"] != 1]
    unique = len({r["nonce"] for r in soak.rows})
    result = {"evidence": "MOCK", "binary_sha256": hashlib.sha256(pathlib.Path(soak.ntl).read_bytes()).hexdigest(), "minutes": round((time.time() - began) / 60, 1), "sessions": args.sessions, "projects": args.projects,
              "turns": len(soak.rows), "unique_ids": unique, "lost": sum(r["answers"] == 0 or not r["messages"] or not r["prior_messages"] for r in soak.rows), "doubled": sum(r["messages"] > 1 or r["answers"] > 1 or r["prior_messages"] > 1 for r in soak.rows), "foreign": sum(r["foreign"] for r in soak.rows), "bad": bad,
              "faults": dict(soak.faults) | dict(collections.Counter(r["fault"] for r in soak.rows if r["fault"] and r["fault"] not in ("ghép", "sự cố chung"))),
              "calm_turns": len(calm), "p50_s": at(0.5), "p95_s": at(0.95), "server_first": first, "server_last": usage[-1] if usage else first, "rss_max_mib": max([u["rss_mib"] for u in usage] or [0])}
    print(json.dumps(result, ensure_ascii=False, indent=1))
    if args.out:
        args.out.write_text(json.dumps(result, ensure_ascii=False, indent=1) + "\n")
    soak.server.p.kill()
    shutil.rmtree(soak.work, ignore_errors=True)
    raise SystemExit(bool(bad) or unique != len(soak.rows) or any(session.is_alive() for session in soak.sessions))


if __name__ == "__main__":
    main()
