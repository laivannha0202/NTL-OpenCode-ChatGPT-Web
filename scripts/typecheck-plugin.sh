#!/usr/bin/env bash
# Kiểm tra kiểu của plugin bằng Bun nằm sẵn trong OpenCode, nên không cần node hay bun riêng. Tải package theo lockfile.
set -euo pipefail
cd "$(dirname "$0")/../plugin"
opencode=$(command -v opencode || echo "$HOME/.opencode/bin/opencode")
home=$(mktemp -d); trap 'rm -rf "$home"' EXIT
export HOME="$home" BUN_BE_BUN=1
"$opencode" install --frozen-lockfile --ignore-scripts >/dev/null
"$opencode" node_modules/typescript/bin/tsc -p .
echo "PASS typecheck plugin"
