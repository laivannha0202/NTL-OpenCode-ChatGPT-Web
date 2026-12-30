#!/usr/bin/env bash
# Chạy các việc của .github/workflows/ci.yml trên máy này, từ clone sạch của HEAD. Không cần GitHub Actions.
# Dùng: TUNNEL_CLIENT=/đường/dẫn/tunnel-client scripts/ci-local.sh
# Ghi kết quả vào docs/ci-local.json khi mọi việc đạt. Việc bị bỏ qua tính là hỏng.
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
if ! command -v cargo >/dev/null && [ -x "$HOME/.cache/ntl-toolchain/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$HOME/.cache/ntl-toolchain/rustup" CARGO_HOME="$HOME/.cache/ntl-toolchain/cargo"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
[ -z "$(git status --porcelain)" ] || { echo "cây làm việc chưa sạch, hãy commit trước" >&2; exit 1; }
sha=$(git rev-parse HEAD)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
git clone -q "$repo" "$work/ntl"
cd "$work/ntl"
git checkout -q --detach "$sha"

step() {
  local name=$1; shift
  echo "== $name"
  if ! "$@" > "$work/log" 2>&1; then tail -40 "$work/log"; echo "FAIL $name" >&2; exit 1; fi
  if grep '^SKIPPED' "$work/log"; then echo "FAIL $name: có phần bị bỏ qua" >&2; exit 1; fi
  echo "PASS $name"
}
step msrv cargo +1.89.0 check --locked
step "rust, plugin, TUI, tunnel, report" scripts/verify.sh
step package scripts/package-linux.sh
step package_test scripts/package_test.sh
[ -z "$(git status --porcelain)" ] || { echo "FAIL kiểm tra làm thay đổi cây mã" >&2; exit 1; }

python3 - "$repo/docs/ci-local.json" "$sha" "$(rustc --version)" "$(uname -sr)" <<'PY'
import json, sys, time
path, sha, rustc, system = sys.argv[1:]
json.dump({"commit": sha, "result": "PASS", "where": "máy của chủ repo, không phải GitHub Actions", "finished_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
           "system": system, "rustc": rustc, "steps": ["msrv", "verify", "package", "package_test"]}, open(path, "w"), ensure_ascii=False, indent=2)
open(path, "a").write("\n")
PY
echo "PASS CI cục bộ cho $sha. Kết quả: docs/ci-local.json"
