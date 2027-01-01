#!/usr/bin/env python3
"""Chứng minh thư của một binary ứng viên: mã nguồn nào, công cụ nào, tài nguyên nào, SHA256 nào. `check` tính lại mọi thứ từ tệp đang có.

  candidate.py make BINARY OUT.json      chạy trong cây mã đã build ra BINARY
  candidate.py check BINARY MANIFEST     binary, plugin, thẻ, dashboard, bài thử và bộ chấm có đúng là bản trong manifest không
  candidate.py self-test                 đổi từng tài nguyên một, và manifest thiếu hoặc hỏng, phải bị phát hiện

Phiên bản 0.6.1 không phải định danh: hai bản build khác nhau có thể cùng số đó. Định danh là SHA256 của binary.
"""
import hashlib, json, os, pathlib, shutil, subprocess, sys, tempfile
from cases import ok

ROOT = pathlib.Path(__file__).resolve().parent.parent
# Những gì nằm trong binary hoặc chấm nó. Đổi một tệp trong này là một ứng viên khác hoặc một bài chấm khác.
PARTS = {
    "plugin": ["plugin/ntl-web/tui.tsx", "plugin/ntl-web/server.ts"],
    "card": ["src/relay.html"],
    "dashboard": ["src/dashboard/index.html", "src/dashboard/app.js", "src/dashboard/style.css"],
    "live_tests": ["scripts/live_v622.py", "scripts/live_budget.py", "scripts/live_preflight.py",
                   "scripts/live_v62.py", "scripts/live_v61.py", "scripts/live_v6.py", "scripts/terminal.py", "scripts/gui_terminal.py",
                   "scripts/page.py", "scripts/cases.py", "scripts/candidate.py", "scripts/pdf_grade.py", "scripts/pdf_fixtures.py", "scripts/report_v622.py",
                   "ban-giao-v6-2-1/pdf-plan.json", "tests/fixtures/pdf-v621/locked.pdf"],
    "local_tests": ["scripts/verify.sh", "scripts/ci-local.sh", "scripts/web_test.py", "scripts/opencode_test.py", "scripts/browser_test.py", "scripts/dashboard_test.py", "scripts/tunnel_test.py", "scripts/terminals_test.py",
                    "scripts/build-release.sh", "scripts/package-linux.sh", "scripts/package_test.sh", "scripts/soak.py", "scripts/bench.py",
                    "scripts/pdf_grade.py", "scripts/pdf_grade_test.py", "scripts/pdf_fixtures.py", "scripts/user-install.py", "scripts/ui_fixture_test.py",
                    "scripts/user_install_test.py", "scripts/device_watch.py", "scripts/ntl-release-feed.sh", "scripts/ntl-update-timer.sh",
                    "scripts/live_v622_test.py", "scripts/report_v622.py", "scripts/daily_test.py", "scripts/install-bundle.py"],
    "locks": ["Cargo.lock", "plugin/bun.lock"],
}


def sha(path):
    with pathlib.Path(path).open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def out(*argv):
    try:
        done = subprocess.run(argv, cwd=ROOT, capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return None
    lines = done.stdout.strip().splitlines()
    return lines[-1].strip() if done.returncode == 0 and lines else None


def parts(root=ROOT, names=PARTS):
    """Mã băm của từng nhóm. Nhóm thiếu tệp là None, không bao giờ bằng bản trong manifest."""
    def one(files):
        try:
            return hashlib.sha256("".join(f"{f} {sha(pathlib.Path(root) / f)}\n" for f in files).encode()).hexdigest()
        except OSError:
            return None
    return {name: one(PARTS[name]) for name in names}


def tunnel_client():
    path = os.environ.get("TUNNEL_CLIENT") or shutil.which("tunnel-client")
    return (out(path, "--version") or "").split(" ")[0] or None if path else None


def make(binary):
    missing = [name for name, value in parts().items() if value is None]
    if missing:
        raise SystemExit(f"FAIL thiếu tệp của {', '.join(missing)}")
    opencode = shutil.which("opencode") or os.path.expanduser("~/.opencode/bin/opencode")
    return {
        "binary_sha256": sha(binary), "binary_bytes": os.path.getsize(binary), "version": out(binary, "--version"),
        "source_sha": out("git", "rev-parse", "HEAD"), "source_tree": out("git", "rev-parse", "HEAD^{tree}"), "source_clean": not subprocess.run(
            ["git", "status", "--porcelain"], cwd=ROOT, capture_output=True).stdout,
        "cargo_lock_sha256": sha(ROOT / "Cargo.lock"), "rustc": out("rustc", "--version"), "cargo": out("cargo", "--version"),
        "target": "x86_64-unknown-linux-gnu", "features": "default", "build": "cargo build --release --locked", "rustflags": os.environ.get("RUSTFLAGS") and "--remap-path-prefix",
        "opencode": out(opencode, "--version"), "browser": out("brave-browser-stable", "--version"), "tunnel_client": tunnel_client(), "parts_sha256": parts(),
    }


def check(binary, manifest, names=("live_tests",), root=ROOT):
    """Trả lý do không khớp, hoặc chuỗi rỗng. Gói đã giải nén chỉ có bài thử thật, nên đó là nhóm mặc định."""
    try:
        if sha(binary) != manifest["binary_sha256"]:
            return "SHA256 của binary khác manifest"
        if manifest["source_clean"] is not True:
            return "ứng viên được build từ cây chưa sạch"
        known = manifest["parts_sha256"]
        if not isinstance(known, dict):
            return "manifest thiếu mã băm từng phần"
    except (KeyError, TypeError, OSError) as e:
        return f"manifest thiếu hoặc hỏng: {e!r}"
    now = parts(root, names)
    other = [name for name in names if now[name] is None or now[name] != known.get(name)]
    return f"khác manifest: {', '.join(other)}" if other else ""


def self_test():
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        for path in {f for files in PARTS.values() for f in files}:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(path)
        binary = root / "ntl"
        binary.write_bytes(b"x")
        good = {"binary_sha256": sha(binary), "source_clean": True, "parts_sha256": parts(root)}
        seen = lambda manifest=good: check(binary, manifest, PARTS, root)
        ok(seen() == "", "manifest đúng được nhận", seen())
        for name, files in PARTS.items():
            for path in files:
                kept = (root / path).read_text()
                (root / path).write_text(kept + "x")
                changed = seen()
                (root / path).unlink()
                gone = seen()
                (root / path).write_text(kept)
                if name not in changed or name not in gone:
                    ok(False, f"đổi hoặc mất {path} bị phát hiện")
        ok(True, "đổi hoặc mất từng tài nguyên đều bị phát hiện")
        ok(seen({**good, "parts_sha256": {k: v for k, v in good["parts_sha256"].items() if k != "card"}}) != "", "manifest thiếu một nhóm bị từ chối")
        ok(all(seen(bad) for bad in ({}, None, {**good, "source_clean": False}, {**good, "binary_sha256": "0"})), "manifest rỗng, hỏng, của bản khác hay cây bẩn bị từ chối")


def main():
    if sys.argv[1:] == ["self-test"]:
        return self_test()
    if len(sys.argv) != 4 or sys.argv[1] not in ("make", "check"):
        raise SystemExit(__doc__)
    if sys.argv[1] == "make":
        pathlib.Path(sys.argv[3]).write_text(json.dumps(make(str(pathlib.Path(sys.argv[2]).resolve())), ensure_ascii=False, indent=2) + "\n")
        return
    try:
        manifest = json.loads(pathlib.Path(sys.argv[3]).read_text())
    except (OSError, ValueError) as e:
        raise SystemExit(f"FAIL không đọc được manifest: {e}")
    why = check(sys.argv[2], manifest, PARTS)
    print("FAIL " + why if why else "PASS binary và mọi tài nguyên đúng là ứng viên trong manifest")
    raise SystemExit(bool(why))


if __name__ == "__main__":
    main()
