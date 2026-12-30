#!/usr/bin/env bash
# Mọi kiểm tra không cần tài khoản. Không gọi ChatGPT. SKIP_OPENCODE=1 để bỏ phần cần OpenCode 2.x.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
if [ "${SKIP_OPENCODE:-}" != 1 ]; then
  opencode=$(command -v opencode || echo "$HOME/.opencode/bin/opencode")
  # OpenCode mang sẵn Bun, nên không cần cài node hay bun riêng.
  home=$(mktemp -d); trap 'rm -rf "$home"' EXIT
  (cd plugin && export HOME="$home" BUN_BE_BUN=1 && "$opencode" install --frozen-lockfile --ignore-scripts >/dev/null \
    && "$opencode" node_modules/typescript/bin/tsc -p .)
  echo "PASS typecheck plugin"
  python3 scripts/opencode_test.py target/release/ntl
fi
