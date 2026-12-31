#!/usr/bin/env python3
"""Tìm khóa, tunnel ID thật và đường dẫn máy cá nhân trong tệp tracked và trong các commit từ mốc V5.

Chỉ in vị trí và loại, không in giá trị. Phạm vi: cây hiện tại, và phần thêm vào từ --since tới HEAD nếu có Git.
Dùng: scripts/check_secrets.py [--since COMMIT]
"""
import argparse, pathlib, re, subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
V5 = "aa527d20298c1700007675cc5a87e44526e96ee4"
KINDS = {
    "khóa OpenAI": r"sk-(?:proj|svcacct|admin)-[A-Za-z0-9_-]{40,}|sk-[A-Za-z0-9]{40,}",
    "khóa GitHub": r"gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{40,}",
    "khóa AWS": r"AKIA[0-9A-Z]{16}",
    "khóa riêng": r"-----BEGIN [A-Z ]*PRIVATE KEY-----\n[A-Za-z0-9+/=]{40}",
    "tunnel ID": r"tunnel_[0-9a-f]{32}",
    "đường dẫn cá nhân": r"/home/(?!TÊN|x/|\[a-z\])[a-z][a-z0-9_-]+/",
}
# Giá trị mẫu mà bài thử cố ý dùng.
SAMPLES = re.compile(r"tunnel_(?:0123456789abcdef){2}|tunnel_(?:0a){16}")


def scan(where, text):
    found = []
    for kind, pattern in KINDS.items():
        for match in re.finditer(pattern, text):
            if not SAMPLES.fullmatch(match[0]):
                found.append(f"{where}:{text.count(chr(10), 0, match.start()) + 1}: {kind}")
    return found


def git(*args):
    return subprocess.run(["git", "-C", ROOT, *args], capture_output=True, text=True, errors="replace")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--since", default=V5)
    since = parser.parse_args().since
    # Bộ quét phải bắt được thứ nó tìm.
    assert len(scan("x", "sk-proj-" + "a1B2" * 12 + " tunnel_" + "9f" * 16 + " /home/" + "ai" + "/x")) == 3
    files = [f for f in git("ls-files", "-z").stdout.split("\0") if f and (ROOT / f).is_file()]
    found = [hit for f in files for hit in scan(f, (ROOT / f).read_text(errors="replace"))]
    covered = f"{len(files)} tệp tracked"
    if git("cat-file", "-e", since).returncode == 0:
        added = "\n".join(l[1:] for l in git("log", "-p", "--format=", f"{since}..HEAD").stdout.splitlines() if l.startswith("+") and not l.startswith("+++"))
        found += scan(f"lịch sử {since[:7]}..HEAD", added)
        covered += f" và phần thêm vào từ {since[:7]}"
    for hit in found:
        print("FAIL", hit)
    if found:
        raise SystemExit(1)
    print(f"PASS không thấy khóa, tunnel ID hay đường dẫn cá nhân trong {covered}. Lịch sử cũ hơn không được quét")


main()
