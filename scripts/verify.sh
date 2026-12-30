#!/usr/bin/env bash
# Mọi kiểm tra không cần tài khoản. Không gọi ChatGPT. SKIP_OPENCODE=1 để bỏ phần cần OpenCode 2.x.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
python3 scripts/check_report.py
python3 scripts/check_report_v4.py
python3 scripts/live_test_test.py
python3 scripts/check_docs.py target/release/ntl
if [ "${SKIP_OPENCODE:-}" = 1 ]; then
  echo "SKIPPED plugin và TUI: SKIP_OPENCODE=1"
else
  scripts/typecheck-plugin.sh
  python3 scripts/opencode_test.py target/release/ntl
fi
# Tự in SKIPPED khi chưa có tunnel-client.
python3 scripts/tunnel_test.py target/release/ntl
