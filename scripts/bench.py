#!/usr/bin/env python3
"""Đo binary release trên repo sinh theo seed. Không có mạng, không gửi gì đi.

  scripts/bench.py [ntl] [--baseline ntl_cũ] [--sizes 1000,10000,50000] [--seed 7] [--out kết-quả.json]

Mỗi lệnh CLI chạy qua /usr/bin/time để RSS đỉnh là của riêng ntl, không lẫn tiến trình Python. ntl gọi git và bwrap;
thời gian gồm cả chúng, còn RSS đỉnh là của tiến trình lớn nhất trong nhóm. "đầu tiên" là lần gọi ngay sau khi tạo repo,
page cache của hệ điều hành không bị xóa. HOME và mọi thư mục XDG nằm trong thư mục tạm của lượt đo.
Trên 10000 tệp, các lệnh tạo worktree chạy 5 lần thay cho 20. find_symbol "cold" là lần gọi ngay sau khi xóa chỉ mục.
Binary không có find_symbol thì bỏ qua bước đó.
"""
import argparse, json, os, pathlib, platform, random, re, shutil, statistics, subprocess, tempfile, time

HERE = pathlib.Path(__file__).resolve().parent.parent
DIFF = '@@ -5,2 +5,2 @@\n     """Trả về a + b."""\n-    return a + abs(b)\n+    return a + b\n'


def git(repo, *args):
    subprocess.run(["git", "-C", repo, "-c", "user.name=b", "-c", "user.email=b@localhost", *args], check=True, capture_output=True)


def fixture(repo, size, seed):
    """3 tệp là fixtures/sum. Lớn hơn: thêm mã UTF-8 lồng thư mục, nhị phân, tệp lớn, tệp phải loại và khóa mồi."""
    subprocess.run([HERE / "scripts/fixture.sh", repo], check=True)
    rng = random.Random(seed)
    for i in range(size - 3):
        folder = repo / f"src/m{i % 37:02}/k{i % 11:02}"
        folder.mkdir(parents=True, exist_ok=True)
        if i % 100 == 1:
            (folder / f"anh{i}.bin").write_bytes(rng.randbytes(4096))
        elif i % 100 == 2:
            (folder / f".env.{i}").write_text(f"KEY=mồi-{i}\n")
        elif i % 1000 == 3:
            (folder / f"lon{i}.txt").write_text("dòng dữ liệu dài\n" * 60000)
        elif i % 1000 == 4:
            (folder / f"khoa{i}.py").write_text("K = 'ghp_" + "a1B2" * 9 + "'\n")
        else:
            body = "".join(f"def ham_{i}_{n}(x):\n    \"\"\"Cộng số {rng.randrange(999)}.\"\"\"\n    return x + {rng.randrange(999)}\n\n" for n in range(8))
            (folder / f"tep{i}.py").write_text(body)
    if size > 3:
        git(repo, "add", "-Af")
        git(repo, "commit", "-qm", "bench")
        for path in sorted(repo.glob("src/m00/k00/*.py"))[:5]:
            path.write_text(path.read_text() + "# sửa dở\n")


class Ntl:
    def __init__(self, binary, repo, work):
        self.binary, self.repo = binary, repo
        # NTL_XDG_* và NTL_PROFILE được ưu tiên hơn XDG_*, nên không được lọt từ ngoài vào.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("NTL_")}
        self.env.update({"HOME": f"{work}/h", "XDG_CONFIG_HOME": f"{work}/c", "XDG_STATE_HOME": f"{work}/s",
                         "XDG_CACHE_HOME": f"{work}/k", "XDG_DATA_HOME": f"{work}/d"})

    def run(self, *args, codes=(0,)):
        started = time.perf_counter()
        out = subprocess.run(["/usr/bin/time", "-q", "-f", "@@@%M", self.binary, "--json", *args], cwd=self.repo, env=self.env, capture_output=True)
        ms = (time.perf_counter() - started) * 1000
        if out.returncode not in codes:
            raise SystemExit(f"{args}: {out.stdout[-500:]} {out.stderr[-500:]}")
        rss = int(re.findall(rb"@@@(\d+)", out.stderr)[-1])
        return ms, rss, json.loads(out.stdout)


def summary(samples):
    times = sorted(s[0] for s in samples)
    return {"runs": len(times), "p50_ms": round(statistics.median(times), 2), "p95_ms": round(times[max(0, -(-len(times) * 95 // 100) - 1)], 2),
            "max_ms": round(times[-1], 2), "peak_rss_mib": round(max(s[1] for s in samples) / 1024, 1)}


class Mcp:
    def __init__(self, ntl):
        self.p = subprocess.Popen([ntl.binary, "mcp", "serve"], cwd=ntl.repo, env=ntl.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.id = 0
        self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "bench", "version": "1"}})
        self.write({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def write(self, message):
        self.p.stdin.write((json.dumps(message) + "\n").encode())
        self.p.stdin.flush()

    def ask(self, method, params):
        self.id += 1
        self.write({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        return json.loads(self.p.stdout.readline())

    def call(self, tool, **arguments):
        started = time.perf_counter()
        body = self.ask("tools/call", {"name": tool, "arguments": arguments})["result"]
        if body.get("isError"):
            raise SystemExit(f"{tool}: {body}")
        return (time.perf_counter() - started) * 1000, self.memory("VmHWM"), body["structuredContent"]

    def memory(self, key):
        return next(int(l.split()[1]) for l in open(f"/proc/{self.p.pid}/status") if l.startswith(key))

    def pss_mib(self):
        with open(f"/proc/{self.p.pid}/smaps_rollup") as rollup:
            return round(next(int(l.split()[1]) for l in rollup if l.startswith("Pss:")) / 1024, 1)

    def ticks(self):
        return sum(map(int, open(f"/proc/{self.p.pid}/stat").read().rsplit(")", 1)[1].split()[11:13]))

    def close(self):
        self.p.stdin.close()
        self.p.wait()


def measure(binary, size, seed, idle):
    work = pathlib.Path(tempfile.mkdtemp(prefix="ntl-bench-"))
    try:
        repo = work / "repo"
        started = time.perf_counter()
        fixture(repo, size, seed)
        result = {"files": size, "fixture_s": round(time.perf_counter() - started, 2)}
        ntl = Ntl(binary, repo, work)
        runs = 20 if size <= 10000 else 5
        ntl.run("init", "--test", "ok=true")
        packs, by_file = [], []
        for _ in range(runs):
            packs.append(ntl.run("pack", "--yes", "sửa calc.py"))
            ntl.run("cancel")
        for _ in range(runs):
            by_file.append(ntl.run("pack", "--yes", "--file", "calc.py", "x"))
            last = by_file[-1][2]
            if len(by_file) < runs:
                ntl.run("cancel")
        result["pack_query"], result["pack_file"] = summary(packs), summary(by_file)
        result["packet_bytes"] = os.path.getsize(last["packet"])
        ntl.run("cancel")
        # Đáp án biết trước: hỏi bằng tên tệp và bằng tên hàm. Bản không tìm được theo tên hàm từ chối, ghi null.
        result["selection"] = {}
        by_symbol = {"README.md", *(str(p.relative_to(repo)) for p in repo.glob("src/*/*/tep77.py"))}
        for label, request, want in (("file", "sửa calc.py", {"calc.py", "tests/test_calc.py", "README.md"}), ("symbol", "ham_77_3() trả sai", by_symbol)):
            got = ntl.run("pack", "--yes", request, codes=(0, 3))[2]
            chosen = set(got.get("files", []))
            result["selection"][label] = None
            if chosen:
                result["selection"][label] = {"wanted": len(want), "found": len(want & chosen), "extra": len(chosen - want), "packet_bytes": os.path.getsize(got["packet"])}
                ntl.run("cancel")
        trees = []
        for n in range(5):
            started = time.perf_counter()
            git(repo, "worktree", "add", "--quiet", "--detach", f"{work}/w{n}", "HEAD")
            trees.append(((time.perf_counter() - started) * 1000, 0))
            git(repo, "worktree", "remove", "--force", f"{work}/w{n}")
        result["git_worktree_add_alone"] = summary(trees)
        last = ntl.run("pack", "--yes", "--file", "calc.py", "x")[2]
        first = ntl.run("status")
        result["status_first_ms"] = round(first[0], 2)
        result["status_hot"] = summary([ntl.run("status") for _ in range(100)])
        import hashlib
        reply = {"schema_version": 1, "task_id": last["task_id"], "base_sha": last["base_sha"], "generation": last["generation"], "tests": ["ok"], "summary": "s",
                 "changes": [{"path": "calc.py", "old_sha256": hashlib.sha256((repo / "calc.py").read_bytes()).hexdigest(), "diff": DIFF}]}
        (work / "r.json").write_text(json.dumps(reply))
        result["validate_patch"] = summary([ntl.run("apply", "--dry-run", str(work / "r.json")) for _ in range(20)])
        result["test_run"] = summary([ntl.run("test", "ok") for _ in range(5)])
        result["apply_and_test"] = summary([ntl.run("apply", str(work / "r.json"))])
        follow = []
        for _ in range(runs):
            follow.append(ntl.run("follow", "--task", last["task_id"], "Bạn vừa thay dòng nào?"))
            (work / "a.json").write_text(json.dumps({**reply, "generation": follow[-1][2]["generation"], "changes": []}))
            ntl.run("apply", str(work / "a.json"))
        result["follow"] = summary(follow)
        result["clean"] = summary([ntl.run("clean")])

        packet = ntl.run("pack", "--yes", "--channel", "web-mcp", "sửa calc.py")[2]["packet"]
        token = re.search(r"task_token: (\S+)", pathlib.Path(packet).read_text())[1]
        mcp = Mcp(ntl)
        try:
            before = mcp.ticks()
            time.sleep(idle)
            result["mcp_idle"] = {"seconds": idle, "rss_mib": round(mcp.memory("VmRSS") / 1024, 1), "pss_mib": mcp.pss_mib(),
                                  "cpu_percent": round((mcp.ticks() - before) / os.sysconf("SC_CLK_TCK") / idle * 100, 3)}
            result["mcp_read_slice"] = summary([mcp.call("read_slice", task_token=token, path="calc.py") for _ in range(20)])
            result["mcp_list_files"] = summary([mcp.call("list_files", task_token=token) for _ in range(20)])
            found = [mcp.call("search_text", task_token=token, text="không có chuỗi này") for _ in range(20)]
            result["mcp_search_text"] = summary(found)
            common = "def ham_77_" if size > 80 else "def add"
            result["mcp_search_hit"] = summary([mcp.call("search_text", task_token=token, text=common) for _ in range(20)])
            if any(t["name"] == "find_symbol" for t in mcp.ask("tools/list", {})["result"]["tools"]):
                name = "ham_77_3" if size > 80 else "add"
                cold = []
                for _ in range(5):
                    shutil.rmtree(work / "k/ntl/index", ignore_errors=True)
                    cold.append(mcp.call("find_symbol", task_token=token, name=name))
                warm = [mcp.call("find_symbol", task_token=token, name=name) for _ in range(20)]
                if not warm[-1][2]["definitions"]:
                    raise SystemExit(f"find_symbol không thấy {name}: {warm[-1][2]}")
                result["mcp_find_symbol_cold"], result["mcp_find_symbol_warm"] = summary(cold), summary(warm)
                result["index_bytes"] = sum(f.stat().st_size for f in (work / "k/ntl/index").iterdir())
            result["mcp_after_calls_pss_mib"] = mcp.pss_mib()
            total = mcp.call("list_files", task_token=token)[2]["total"]
            tracked = subprocess.run(["git", "-C", repo, "ls-files", "-z"], capture_output=True).stdout.count(b"\0")
            result["tracked"], result["shareable"] = tracked, total
            # Theo đường dẫn. files_not_searched không so được giữa các bản: từ 0.6 nó chỉ đếm tệp có chứa chuỗi đang tìm.
            result["skipped_ratio"] = round((tracked - total) / tracked, 4)
        finally:
            mcp.close()
        return result
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("ntl", nargs="?", default=str(HERE / "target/release/ntl"))
    parser.add_argument("--baseline")
    parser.add_argument("--sizes", default="3,1000,10000")
    parser.add_argument("--seed", type=int, default=7)
    parser.add_argument("--idle", type=int, default=20)
    parser.add_argument("--out")
    args = parser.parse_args()
    sizes = [int(s) for s in args.sizes.split(",")]
    # Khoảng 10 KiB mỗi tệp, nhân các bản sao: repo, object, worktree, bản sao cho test.
    if shutil.disk_usage(tempfile.gettempdir()).free < max(sizes) * 10240 * 6:
        raise SystemExit("không đủ dung lượng trống cho kích thước này")
    report = {"machine": platform.platform(), "seed": args.seed, "binaries": {}}
    for label, binary in (("baseline", args.baseline), ("current", args.ntl)):
        if binary:
            path = pathlib.Path(binary).resolve()
            report["binaries"][label] = {"mib": round(path.stat().st_size / 2**20, 2), "results": [measure(str(path), s, args.seed, args.idle) for s in sizes]}
    text = json.dumps(report, ensure_ascii=False, indent=2)
    if args.out:
        pathlib.Path(args.out).write_text(text + "\n")
    for label, data in report["binaries"].items():
        print(f"\n{label}: {data['mib']} MiB")
        for r in data["results"]:
            print(f"  chọn tệp: {r['selection']}")
            print(f"  {r['files']} tệp, tạo fixture {r['fixture_s']} s, MCP rảnh RSS {r['mcp_idle']['rss_mib']} MiB, PSS {r['mcp_idle']['pss_mib']} MiB (sau các lệnh {r['mcp_after_calls_pss_mib']} MiB), CPU {r['mcp_idle']['cpu_percent']}%, gói {r['packet_bytes']} byte, bỏ qua {r['skipped_ratio']:.1%}")
            for key, value in r.items():
                if isinstance(value, dict) and "p50_ms" in value:
                    print(f"    {key:<22} {value['runs']:>3} lần  p50 {value['p50_ms']:>8} ms  p95 {value['p95_ms']:>8} ms  RSS đỉnh {value['peak_rss_mib']} MiB")


main()
