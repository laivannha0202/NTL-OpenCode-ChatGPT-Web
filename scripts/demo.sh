#!/usr/bin/env bash
# Chu trình đầy đủ trên repo tạm, phản hồi là fixture cố định, không có AI. Không đụng dự án hay cấu hình thật.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
ntl=$(realpath "${1:-$here/target/release/ntl}")
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
export XDG_CONFIG_HOME="$tmp/c" XDG_STATE_HOME="$tmp/s" XDG_CACHE_HOME="$tmp/k"
"$here/scripts/fixture.sh" "$tmp/repo"; cd "$tmp/repo"
"$ntl" init --test 'unit=python3 -m unittest discover -s tests -v' >/dev/null
"$ntl" --json pack --yes 'Sửa lỗi hàm cộng trong calc.py' > "$tmp/pack.json"
python3 - "$tmp/pack.json" > "$tmp/reply.json" <<'PY'
import hashlib, json, sys
t = json.load(open(sys.argv[1]))
print(json.dumps({"schema_version": 1, "task_id": t["task_id"], "base_sha": t["base_sha"], "generation": 1, "tests": ["unit"],
  "summary": "abs() làm sai số âm", "changes": [{"path": "calc.py", "old_sha256": hashlib.sha256(open("calc.py", "rb").read()).hexdigest(),
  "diff": "@@ -5,2 +5,2 @@\n     \"\"\"Trả về a + b.\"\"\"\n-    return a + abs(b)\n+    return a + b\n"}]}))
PY
"$ntl" apply "$tmp/reply.json" >/dev/null
"$ntl" report
