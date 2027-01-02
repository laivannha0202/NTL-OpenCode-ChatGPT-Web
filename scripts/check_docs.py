#!/usr/bin/env python3
"""Đối chiếu tài liệu với binary: lệnh con và cờ của ntl phải có trong --help, liên kết nội bộ phải tồn tại. Dùng: scripts/check_docs.py [ntl]"""
import pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
NTL = sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/ntl"
DOCS = [p for p in [*ROOT.glob("*.md"), *(ROOT / "docs").glob("*.md")] if p.name != "CHANGELOG.md"]
helps, bad = {}, []


def usage(*command):
    if command not in helps:
        out = subprocess.run([NTL, *command, "--help"], capture_output=True, text=True)
        helps[command] = out.stdout if out.returncode == 0 else None
    return helps[command]


plugin = (ROOT / "plugin/ntl-web/tui.tsx").read_text()
commands = set(re.findall(r'(?:add\(|slash:\s*\{\s*name:\s*)"(ntl[a-z-]*)"', plugin))

for doc in DOCS:
    text = doc.read_text()
    name = doc.relative_to(ROOT)
    for target in re.findall(r"\]\((?!https?:)([^)#]+)", text):
        if not (doc.parent / target).exists():
            bad.append(f"{name}: liên kết hỏng {target}")
    code = re.findall(r"```sh\n(.*?)```", text, re.S) + re.findall(r"`([^`\n]+)`", text)
    for line in "\n".join(code).splitlines():
        for call in re.findall(r"(?:^|[\s/])ntl ((?:--root \S+ )?[a-z][^#`;|]*)", line.split(" #")[0]):
            words = re.sub(r"^--root \S+ ", "", call).split(" -- ")[0].split()
            command = (words[0],)
            if usage(*command) is None:
                bad.append(f"{name}: không có lệnh ntl {words[0]}")
                continue
            if words[0] in ("mcp", "probe", "auth", "browser", "tunnel", "profile", "skills", "update", "improve", "dashboard") and len(words) > 1:
                command = tuple(words[:2])
            for flag in (w.split("=")[0] for w in words[1:] if w.startswith("--")):
                if not re.search(rf"{flag}\b", usage(*command) or ""):
                    bad.append(f"{name}: ntl {' '.join(command)} không có {flag}")
    for slash in re.findall(r"`/(ntl[a-z-]*)", text):
        if slash not in commands:
            bad.append(f"{name}: plugin không có /{slash}")

for line in sorted(set(bad)):
    print("FAIL", line)
if bad:
    raise SystemExit(1)
print(f"PASS {len(DOCS)} tài liệu khớp --help, plugin và cây tệp")
