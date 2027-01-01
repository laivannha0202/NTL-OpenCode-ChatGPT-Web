"""Existing routing/lifecycle tests simulate a previously checked OpenCode, not compatibility."""
import hashlib
import json
import pathlib


def seed_compat(binary, xdg_state_home):
    here = pathlib.Path(__file__).resolve().parent.parent
    binary = pathlib.Path(binary).resolve(strict=True)
    stat = binary.stat()
    stamp = {"canonical_path": str(binary), "dev": stat.st_dev, "ino": stat.st_ino, "size": stat.st_size,
             "mtime": divmod(stat.st_mtime_ns, 10**9), "ctime": divmod(stat.st_ctime_ns, 10**9)}
    contract = hashlib.sha256()
    for name in ("src/guard/opencode_compat.rs", "src/guard.rs", "src/web_host.rs",
                 "plugin/ntl-web/server.ts", "plugin/ntl-web/tui.tsx"):
        contract.update((here / name).read_bytes())
    cache = pathlib.Path(xdg_state_home) / "ntl/opencode-compat"
    cache.mkdir(parents=True, exist_ok=True)
    (cache / "candidate.json").write_text(json.dumps({"binary": stamp, "contract": contract.hexdigest(),
        "status": "READY", "probe": {"version": "2.7.0", "server_build": "2.7.0"}}))
