#!/usr/bin/env python3
"""Chứng minh thư của một binary ứng viên: mã nguồn nào, công cụ nào, tài nguyên nào, SHA256 nào.

  candidate.py make BINARY OUT.json      chạy trong cây mã đã build ra BINARY
  candidate.py check BINARY MANIFEST     binary có đúng là bản trong manifest không

Phiên bản 0.6.1 không phải định danh: hai bản build khác nhau có thể cùng số đó. Định danh là SHA256 của binary.
"""
import hashlib, json, os, pathlib, shutil, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
# Những gì nằm trong binary hoặc chấm nó. Đổi một tệp trong này là một ứng viên khác hoặc một bài chấm khác.
PARTS = {
    "plugin": ["plugin/ntl-web/tui.tsx", "plugin/ntl-web/server.ts"],
    "card": ["src/relay.html"],
    "dashboard": ["src/dashboard/index.html", "src/dashboard/app.js", "src/dashboard/style.css"],
    "live_tests": ["scripts/live_v61.py", "scripts/live_v6.py", "scripts/terminal.py", "scripts/page.py"],
}


def sha(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def out(*argv):
    try:
        done = subprocess.run(argv, cwd=ROOT, capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return None
    lines = done.stdout.strip().splitlines()
    return lines[-1].strip() if done.returncode == 0 and lines else None


def parts():
    one = lambda files: hashlib.sha256("".join(f"{f} {sha(ROOT / f)}\n" for f in files).encode()).hexdigest()
    return {name: one(files) for name, files in PARTS.items()}


def tunnel_client():
    path = os.environ.get("TUNNEL_CLIENT") or shutil.which("tunnel-client")
    return (out(path, "--version") or "").split(" ")[0] or None if path else None


def make(binary):
    opencode = shutil.which("opencode") or os.path.expanduser("~/.opencode/bin/opencode")
    return {
        "binary_sha256": sha(binary), "binary_bytes": os.path.getsize(binary), "version": out(binary, "--version"),
        "source_sha": out("git", "rev-parse", "HEAD"), "source_tree": out("git", "rev-parse", "HEAD^{tree}"), "source_clean": not subprocess.run(
            ["git", "status", "--porcelain"], cwd=ROOT, capture_output=True).stdout,
        "cargo_lock_sha256": sha(ROOT / "Cargo.lock"), "rustc": out("rustc", "--version"), "cargo": out("cargo", "--version"),
        "target": "x86_64-unknown-linux-gnu", "features": "default", "build": "cargo build --release --locked", "rustflags": os.environ.get("RUSTFLAGS") and "--remap-path-prefix",
        "opencode": out(opencode, "--version"), "browser": out("brave-browser-stable", "--version"), "tunnel_client": tunnel_client(), "parts_sha256": parts(),
    }


def check(binary, manifest):
    """Trả lý do không khớp, hoặc chuỗi rỗng."""
    if sha(binary) != manifest["binary_sha256"]:
        return "SHA256 của binary khác manifest"
    if not manifest["source_clean"]:
        return "ứng viên được build từ cây chưa sạch"
    return ""


def main():
    if len(sys.argv) != 4 or sys.argv[1] not in ("make", "check"):
        raise SystemExit(__doc__)
    if sys.argv[1] == "make":
        pathlib.Path(sys.argv[3]).write_text(json.dumps(make(str(pathlib.Path(sys.argv[2]).resolve())), ensure_ascii=False, indent=2) + "\n")
        return
    why = check(sys.argv[2], json.loads(pathlib.Path(sys.argv[3]).read_text()))
    print("FAIL " + why if why else "PASS binary đúng là ứng viên trong manifest")
    raise SystemExit(bool(why))


if __name__ == "__main__":
    main()
