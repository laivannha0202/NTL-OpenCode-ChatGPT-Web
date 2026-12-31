#!/usr/bin/env bash
# Mọi kiểm tra không cần tài khoản. Không gọi ChatGPT. SKIP_OPENCODE=1 để bỏ phần cần OpenCode 2.x.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
cargo build --locked
python3 scripts/check_report.py
python3 scripts/check_report_v4.py
python3 scripts/check_report_v51.py
python3 scripts/check_report_v52.py
python3 scripts/check_report_v6.py
python3 scripts/report_v61.py check
python3 scripts/check_secrets.py
python3 scripts/live_test_test.py
python3 scripts/live_web_test.py target/release/ntl
python3 scripts/check_docs.py target/release/ntl
if [ "${SKIP_OPENCODE:-}" = 1 ]; then
  echo "SKIPPED plugin và TUI: SKIP_OPENCODE=1"
else
  scripts/typecheck-plugin.sh
  echo "== opencode"
  python3 scripts/opencode_test.py target/release/ntl
  # Bốn bài này tự in SKIPPED khi máy không có trình duyệt họ Chromium.
  for mode in auto think; do
    echo "== web_$mode"
    python3 scripts/web_test.py target/release/ntl "$mode"
  done
  echo "== browser"
  python3 scripts/browser_test.py target/debug/ntl
  echo "== dashboard"
  python3 scripts/dashboard_test.py target/debug/ntl
fi
# Tự in SKIPPED khi chưa có tunnel-client.
echo "== tunnel"
python3 scripts/tunnel_test.py target/release/ntl
