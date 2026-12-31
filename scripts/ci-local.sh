#!/usr/bin/env bash
# Kiểm tra đầy đủ trên máy này, từ clone sạch của HEAD. Đây là cổng kiểm tra duy nhất của dự án: không có GitHub Actions.
#   scripts/ci-local.sh prepare   tải crate và gói của plugin theo lockfile. Chỉ bước này dùng mạng
#   scripts/ci-local.sh           MSRV, verify.sh, đóng gói, thử gói. Chạy trong không gian mạng chỉ có loopback
#   scripts/verify.sh quick       kiểm nhanh sau mỗi lần sửa, không cần commit
# TUNNEL_CLIENT=/đường/dẫn/tunnel-client  OLD_NTL=/đường/dẫn/ntl-cũ để thử thêm tunnel, nâng cấp và quay lại.
# Không cần đăng nhập GitHub hay ChatGPT, không gửi yêu cầu nào. Việc bị bỏ qua tính là hỏng.
# Kết quả, log và gói: ${NTL_CI_OUT:-~/.cache/ntl-ci}/<sha>, ngoài repo.
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
base="${NTL_CI_OUT:-${XDG_CACHE_HOME:-$HOME/.cache}/ntl-ci}"
if ! command -v cargo >/dev/null && [ -x "$HOME/.cache/ntl-toolchain/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$HOME/.cache/ntl-toolchain/rustup" CARGO_HOME="$HOME/.cache/ntl-toolchain/cargo"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
case "${1:-}" in
  prepare)
    cargo fetch --locked
    NTL_PLUGIN_CACHE="$base/plugin" scripts/typecheck-plugin.sh
    echo "Đã đủ để chạy không mạng: scripts/ci-local.sh"
    exit 0 ;;
  "") ;;
  *) sed -n '2,9s/^# \?//p' "$0"; [ "$1" = --help ]; exit ;;
esac
# Đường dẫn tương đối sẽ sai sau khi vào clone.
if [ -n "${TUNNEL_CLIENT:-}" ]; then TUNNEL_CLIENT=$(realpath -e "$TUNNEL_CLIENT"); export TUNNEL_CLIENT; fi
if [ -n "${OLD_NTL:-}" ]; then OLD_NTL=$(realpath -e "$OLD_NTL"); export OLD_NTL; fi
[ -z "$(git status --porcelain)" ] || { echo "cây làm việc chưa sạch, hãy commit trước" >&2; exit 1; }
sha=$(git rev-parse HEAD)
tree=$(git rev-parse 'HEAD^{tree}')
out="$base/$sha"
rm -rf "$out"; mkdir -p "$out"
started=$(date -u +%Y-%m-%dT%H:%M:%SZ)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
git clone -q "$repo" "$work/ntl"
cd "$work/ntl"
git checkout -q --detach "$sha"
export NTL_LEDGER="$out/ledger.jsonl" NTL_PLUGIN_CACHE="$base/plugin" CARGO_NET_OFFLINE=true
touch "$NTL_LEDGER"
offline=(bwrap --unshare-net --die-with-parent --dev-bind / / --)
[ "$("${offline[@]}" grep -c : /proc/net/dev)" = 1 ] || { echo "BLOCKED không tạo được không gian mạng riêng bằng bubblewrap" >&2; exit 1; }

write() {
  local opencode tunnel code=0
  opencode=$( (opencode --version || "$HOME/.opencode/bin/opencode" --version) 2>/dev/null | tail -1) || true
  tunnel=$("${TUNNEL_CLIENT:-tunnel-client}" --version 2>/dev/null | cut -d' ' -f1) || true
  python3 scripts/cases.py total "$NTL_LEDGER" "$out/total.json" || code=$?
  python3 - "$out" "$sha" "$tree" "$1" "$(rustc --version)" "$(uname -sr)" "$opencode" "$tunnel" "$started" <<'PY'
import json, sys, time
out, sha, tree, steps_result, rustc, system, opencode, tunnel, started = sys.argv[1:]
rows = [line.rstrip("\n").split("\t") for line in open(f"{out}/steps.tsv")]
steps = [{"name": n, "command": c, "exit_code": int(e), "seconds": int(s), "status": t} for n, c, e, s, t in rows]
total = json.load(open(f"{out}/total.json"))
result = "PASS" if (steps_result, total["result"]) == ("PASS", "PASS") else "FAIL"
json.dump({"tested_sha": sha, "tested_tree": tree, **total, "result": result, "where": "máy của chủ repo, không mạng ngoài", "git_status": "sạch, clone riêng của tested_sha",
           "started_at": started, "finished_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "system": system, "rustc": rustc, "opencode": opencode,
           "tunnel_client": tunnel, "steps": steps}, open(f"{out}/ci-local.json", "w"), ensure_ascii=False, indent=2)
PY
  return "$code"
}

step() {
  local name=$1 code=0 status=PASS started=$SECONDS; shift
  echo "== $name"
  "${offline[@]}" "$@" > "$out/$name.log" 2>&1 || code=$?
  [ "$code" = 0 ] || status=FAIL
  printf '%s\t%s\t%s\t%s\t%s\n' "$name" "$*" "$code" "$((SECONDS - started))" "$status" >> "$out/steps.tsv"
  echo "$status $name, $((SECONDS - started)) giây"
  if [ "$status" != PASS ]; then tail -40 "$out/$name.log"; write FAIL || true; echo "Log: $out" >&2; exit 1; fi
}
step msrv cargo +1.89.0 check --locked
step verify scripts/verify.sh
step package scripts/package-linux.sh
step package_test python3 scripts/cases.py run package -- scripts/package_test.sh
[ -z "$(git status --porcelain)" ] || { echo "FAIL kiểm tra làm thay đổi cây mã" >&2; write FAIL || true; exit 1; }
cp -r dist "$out/dist"
write PASS || { echo "FAIL xem $out/total.json" >&2; exit 1; }
echo "PASS kiểm tra cục bộ cho $sha. Kết quả và gói: $out"
