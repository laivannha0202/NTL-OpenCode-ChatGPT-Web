#!/usr/bin/env bash
# Chạy các việc của .github/workflows/ci.yml trên máy này, từ clone sạch của HEAD. Không cần GitHub Actions.
# Dùng: TUNNEL_CLIENT=/đường/dẫn/tunnel-client OLD_NTL=/đường/dẫn/ntl-cũ scripts/ci-local.sh
# Kết quả, log và gói nằm trong ${NTL_CI_OUT:-~/.cache/ntl-ci}/<sha>, ngoài repo, nên chạy CI không làm bẩn cây mã.
# Việc bị bỏ qua tính là hỏng.
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
if ! command -v cargo >/dev/null && [ -x "$HOME/.cache/ntl-toolchain/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$HOME/.cache/ntl-toolchain/rustup" CARGO_HOME="$HOME/.cache/ntl-toolchain/cargo"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
# Đường dẫn tương đối sẽ sai sau khi vào clone.
if [ -n "${TUNNEL_CLIENT:-}" ]; then TUNNEL_CLIENT=$(realpath -e "$TUNNEL_CLIENT"); export TUNNEL_CLIENT; fi
if [ -n "${OLD_NTL:-}" ]; then OLD_NTL=$(realpath -e "$OLD_NTL"); export OLD_NTL; fi
[ -z "$(git status --porcelain)" ] || { echo "cây làm việc chưa sạch, hãy commit trước" >&2; exit 1; }
sha=$(git rev-parse HEAD)
tree=$(git rev-parse 'HEAD^{tree}')
out="${NTL_CI_OUT:-${XDG_CACHE_HOME:-$HOME/.cache}/ntl-ci}/$sha"
rm -rf "$out"; mkdir -p "$out"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
git clone -q "$repo" "$work/ntl"
cd "$work/ntl"
git checkout -q --detach "$sha"

write() {
  local opencode tunnel
  opencode=$( (opencode --version || "$HOME/.opencode/bin/opencode" --version) 2>/dev/null | tail -1) || true
  tunnel=$("${TUNNEL_CLIENT:-tunnel-client}" --version 2>/dev/null | cut -d' ' -f1) || true
  python3 - "$out" "$sha" "$tree" "$1" "$(rustc --version)" "$(uname -sr)" "$opencode" "$tunnel" <<'PY'
import json, sys, time
out, sha, tree, result, rustc, system, opencode, tunnel = sys.argv[1:]
rows = [line.rstrip("\n").split("\t") for line in open(f"{out}/steps.tsv")]
steps = [{"name": n, "command": c, "exit_code": int(e), "seconds": int(s), "status": t} for n, c, e, s, t in rows]
json.dump({"tested_sha": sha, "tested_tree": tree, "result": result, "where": "máy của chủ repo, không phải GitHub Actions",
           "finished_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "system": system, "rustc": rustc, "opencode": opencode,
           "tunnel_client": tunnel, "steps": steps}, open(f"{out}/ci-local.json", "w"), ensure_ascii=False, indent=2)
PY
}

step() {
  local name=$1 code=0 status=PASS started=$SECONDS; shift
  echo "== $name"
  "$@" > "$out/$name.log" 2>&1 || code=$?
  if [ "$code" != 0 ]; then status=FAIL; elif grep '^SKIPPED' "$out/$name.log"; then status=SKIPPED; fi
  printf '%s\t%s\t%s\t%s\t%s\n' "$name" "$*" "$code" "$((SECONDS - started))" "$status" >> "$out/steps.tsv"
  echo "$status $name"
  if [ "$status" != PASS ]; then tail -40 "$out/$name.log"; write FAIL; echo "Log: $out" >&2; exit 1; fi
}
step msrv cargo +1.89.0 check --locked
step verify scripts/verify.sh
step package scripts/package-linux.sh
step package_test scripts/package_test.sh
[ -z "$(git status --porcelain)" ] || { echo "FAIL kiểm tra làm thay đổi cây mã" >&2; write FAIL; exit 1; }
cp -r dist "$out/dist"
write PASS
echo "PASS CI cục bộ cho $sha. Kết quả và gói: $out"
