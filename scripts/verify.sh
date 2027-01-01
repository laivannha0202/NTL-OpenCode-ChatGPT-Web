#!/usr/bin/env bash
# Mọi kiểm tra không cần tài khoản, chạy ngay trên cây này. Không gọi ChatGPT, không cần GitHub. Kết quả từng ca vào sổ $NTL_LEDGER nếu có.
#   scripts/verify.sh           tất cả
#   scripts/verify.sh quick     sau mỗi nhóm sửa: định dạng, clippy, test Rust, bộ kiểm tra Actions
#   SKIP_OPENCODE=1 scripts/verify.sh     bỏ phần cần OpenCode 2.x
# NTL_JOBS: số nhóm thử giao diện chạy cùng lúc, mặc định 3. Mỗi nhóm có HOME và không gian mạng riêng.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-all}" in all | quick) ;; *) sed -n '2,7s/^# \?//p' "$0"; exit 2 ;; esac
suite() { local name=$1; shift; python3 scripts/cases.py run "$name" "$@"; }
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
suite no_actions -- python3 scripts/check_no_actions.py --self-test
suite cargo --cargo -- cargo test --workspace --locked
[ "${1:-all}" = all ] || exit 0
scripts/build-release.sh
cargo build --locked
suite reports -- python3 scripts/cases.py self-test
suite reports -- python3 scripts/user_install_test.py
suite reports -- python3 scripts/daily_test.py
suite reports -- python3 scripts/live_v622_test.py
suite reports -- python3 scripts/pdf_grade_test.py
suite reports -- python3 scripts/ui_fixture_test.py
for check in check_report check_report_v4 check_report_v51 check_report_v52 check_report_v6 check_secrets live_test_test; do
  suite reports -- python3 "scripts/$check.py"
done
suite reports -- python3 scripts/report_v61.py check
suite reports -- python3 scripts/report_v62.py check
suite reports -- python3 scripts/candidate.py self-test
suite reports -- python3 scripts/live_web_test.py target/release/ntl
suite reports -- python3 scripts/check_docs.py target/release/ntl
if [ "${SKIP_OPENCODE:-}" = 1 ]; then
  echo "SKIPPED plugin và TUI: SKIP_OPENCODE=1"
  exit 0
fi
suite plugin -- scripts/typecheck-plugin.sh
logs=$(mktemp -d); trap 'rm -rf "$logs"' EXIT
gui() { local name=$1 code=0; shift; suite "$name" -- python3 "$@" > "$logs/$name" 2>&1 < /dev/null || code=$?; echo "$code" > "$logs/$name.code"; }
running=0
while read -r name args; do
  if [ "$running" -ge "${NTL_JOBS:-3}" ]; then wait -n; running=$((running - 1)); fi
  # shellcheck disable=SC2086
  gui "$name" $args & running=$((running + 1))
done <<'LIST'
web_auto scripts/web_test.py target/debug/ntl auto
web_think scripts/web_test.py target/debug/ntl think
tunnel scripts/tunnel_test.py target/release/ntl
opencode scripts/opencode_test.py target/release/ntl
browser scripts/browser_test.py target/debug/ntl
dashboard scripts/dashboard_test.py target/debug/ntl
terminals scripts/terminals_test.py target/release/ntl
LIST
wait
failed=0
for name in web_auto web_think tunnel opencode browser dashboard terminals; do
  echo "== $name"; cat "$logs/$name"
  [ "$(cat "$logs/$name.code")" = 0 ] || { echo "FAIL nhóm $name"; failed=1; }
done
exit $failed
