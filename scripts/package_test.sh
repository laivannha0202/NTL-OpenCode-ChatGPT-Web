#!/usr/bin/env bash
# Thử gói trong dist/ như người dùng mới: HOME tạm có dấu cách, không có mã nguồn, không sudo.
# OLD_NTL=/đường/dẫn/ntl-cũ để thử nâng cấp từ bản đó.
set -euo pipefail
cd "$(dirname "$0")/../dist"
sha256sum -c SHA256SUMS
tmp=$(mktemp -d "${TMPDIR:-/tmp}/ntl gói XXXXXX"); trap 'rm -rf "$tmp"' EXIT
tar -xzf ntl-*-linux-x86_64.tar.gz -C "$tmp"
cd "$tmp"/ntl-*
export HOME="$tmp/nhà mới"; mkdir -p "$HOME/.config/opencode"
unset XDG_CONFIG_HOME XDG_STATE_HOME XDG_CACHE_HOME XDG_DATA_HOME
printf '{\n  // của tôi\n  "plugins": ["other"],\n}\n' > "$HOME/.config/opencode/opencode.jsonc"
before=$(cd "$HOME" && find . -type f -exec sha256sum {} + | sort)

find . -type f -printf '%P\n' | grep -v '^MANIFEST.txt$' | LC_ALL=C sort | diff - MANIFEST.txt
if grep -rIlE '/home/[a-z]|ghp_|sk-[A-Za-z0-9]{16}' . | grep -v THIRD_PARTY_LICENSES; then echo "FAIL gói chứa đường dẫn cá nhân hoặc khóa" >&2; exit 1; fi
want=$(python3 -c 'import json; print("ntl", json.load(open("BUILD.json"))["version"])')
[ "$(./ntl --version)" = "$want" ]; echo "PASS $want"
./ntl doctor > "$tmp/doctor.txt" || { cat "$tmp/doctor.txt"; exit 1; }
grep -q '^PASS *sandbox' "$tmp/doctor.txt"; echo "PASS doctor offline"
scripts/demo.sh ./ntl | grep -q '+    return a + b'; echo "PASS demo đỏ rồi xanh"

if [ -n "${OLD_NTL:-}" ]; then "$OLD_NTL" install >/dev/null; echo "PASS cài bản cũ $("$HOME/.local/bin/ntl" --version)"; fi
./ntl install >/dev/null
[ "$("$HOME/.local/bin/ntl" --version)" = "$want" ]; echo "PASS cài hoặc nâng cấp lên $want"
./ntl --json install | python3 -c 'import json,sys; assert all(f["action"] == "unchanged" for f in json.load(sys.stdin)["files"])'; echo "PASS cài lại không đổi gì"
"$HOME/.local/bin/ntl" uninstall --purge >/dev/null
find "$HOME" -depth -type d -empty -delete
[ "$before" = "$(cd "$HOME" && find . -type f -exec sha256sum {} + | sort)" ]; echo "PASS gỡ sạch, cấu hình có sẵn còn nguyên"
