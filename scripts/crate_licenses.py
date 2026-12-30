#!/usr/bin/env python3
"""In giấy phép của mọi crate nằm trong binary Linux, lấy từ đúng nguồn cargo đã tải. Thiếu tệp giấy phép thì ghi rõ."""
import json, pathlib, subprocess

meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-unknown-linux-gnu"],
                                 check=True, capture_output=True, text=True).stdout)
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, stack = set(), [meta["resolve"]["root"]]
while stack:
    current = stack.pop()
    if current in seen:
        continue
    seen.add(current)
    # Bỏ dependency chỉ dùng khi build hoặc test: mã của chúng không nằm trong binary.
    stack += [d["pkg"] for d in nodes[current]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
packages = sorted((p for p in meta["packages"] if p["id"] in seen and p["id"] != meta["resolve"]["root"]), key=lambda p: (p["name"], p["version"]))
print(f"Binary ntl liên kết {len(packages)} crate dưới đây.\n")
for p in packages:
    folder = pathlib.Path(p["manifest_path"]).parent
    print("=" * 78 + f"\n{p['name']} {p['version']}  ({p['license'] or 'xem tệp giấy phép'})\n{p.get('repository') or ''}\n")
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")))
    for f in files:
        print(f"--- {f.name}\n{f.read_text(errors='replace').strip()}\n")
    if not files:
        print("(crate không kèm tệp giấy phép; giấy phép theo SPDX ở trên)\n")
