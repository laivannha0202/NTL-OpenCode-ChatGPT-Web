#!/usr/bin/env python3
"""Đo binary release: thời gian khởi động `ntl status`, RSS và CPU rảnh của MCP server. Dùng: scripts/bench.py [ntl]"""
import json, os, pathlib, platform, shutil, statistics, subprocess, sys, tempfile, time

HERE = pathlib.Path(__file__).resolve().parent.parent
NTL = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "target/release/ntl").resolve())
RUNS, IDLE = 100, 20
work = pathlib.Path(tempfile.mkdtemp(prefix="ntl-bench-"))
env = {**os.environ, "XDG_CONFIG_HOME": f"{work}/c", "XDG_STATE_HOME": f"{work}/s", "XDG_CACHE_HOME": f"{work}/k"}
repo = work / "repo"
try:
    subprocess.run([HERE / "scripts/fixture.sh", repo], check=True)
    run = lambda *a: subprocess.run([NTL, "--json", *a], cwd=repo, env=env, capture_output=True, check=True)
    run("init", "--test", "unit=python3 -m unittest discover -s tests -v")
    run("pack", "--yes", "sửa calc.py")
    run("status")
    times, peak = [], 0
    for _ in range(RUNS):
        start = time.perf_counter()
        pid = os.posix_spawn(NTL, [NTL, "--root", str(repo), "status"], env, file_actions=[(os.POSIX_SPAWN_OPEN, 1, "/dev/null", os.O_WRONLY, 0)])
        _, status, usage = os.wait4(pid, 0)
        times.append((time.perf_counter() - start) * 1000)
        assert status == 0
        peak = max(peak, usage.ru_maxrss)
    server = subprocess.Popen([NTL, "mcp", "serve"], cwd=repo, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    hello = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "b", "version": "1"}}}
    server.stdin.write((json.dumps(hello) + "\n").encode())
    server.stdin.flush()
    server.stdout.readline()
    ticks = lambda: sum(map(int, open(f"/proc/{server.pid}/stat").read().rsplit(")", 1)[1].split()[11:13]))
    before = ticks()
    time.sleep(IDLE)
    cpu = (ticks() - before) / os.sysconf("SC_CLK_TCK") / IDLE * 100
    rss = next(int(l.split()[1]) for l in open(f"/proc/{server.pid}/status") if l.startswith("VmRSS"))
    server.stdin.close()
    server.wait()
    times.sort()
    print(json.dumps({
        "machine": platform.platform(), "runs": RUNS, "status_median_ms": round(statistics.median(times), 2),
        "status_p95_ms": round(times[int(RUNS * 0.95) - 1], 2), "status_peak_rss_mib": round(peak / 1024, 1),
        "mcp_idle_rss_mib": round(rss / 1024, 1), "mcp_idle_cpu_percent": round(cpu, 3), "idle_seconds": IDLE,
        "binary_mib": round(os.path.getsize(NTL) / 2**20, 2), "repo_files": 3,
    }, indent=2))
finally:
    shutil.rmtree(work, ignore_errors=True)
