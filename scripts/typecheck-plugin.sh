#!/usr/bin/env bash
# Kiểm tra kiểu của plugin bằng Bun nằm sẵn trong OpenCode, nên không cần node hay bun riêng. Gói theo lockfile, giữ lại ở $NTL_PLUGIN_CACHE
# để lần sau chạy không mạng.
set -euo pipefail
cd "$(dirname "$0")/../plugin"
opencode=$(command -v opencode || echo "$HOME/.opencode/bin/opencode")
kept=${NTL_PLUGIN_CACHE:+$NTL_PLUGIN_CACHE/$(cat bun.lock package.json | sha256sum | cut -c1-16)}
home=$(mktemp -d); trap 'rm -rf "$home"' EXIT
export HOME="$home" BUN_BE_BUN=1
if [ -n "$kept" ] && [ -d "$kept" ]; then
  rm -rf node_modules; cp -r "$kept" node_modules
else
  "$opencode" install --frozen-lockfile --ignore-scripts >/dev/null
  if [ -n "$kept" ]; then mkdir -p "$(dirname "$kept")"; cp -r node_modules "$kept.part"; mv "$kept.part" "$kept"; fi
fi
"$opencode" node_modules/typescript/bin/tsc -p .
echo "PASS typecheck plugin"
