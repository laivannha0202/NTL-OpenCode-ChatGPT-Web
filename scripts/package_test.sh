#!/usr/bin/env bash
# Thử gói trong dist/ như người dùng mới: HOME tạm có dấu cách, không có mã nguồn, không sudo.
# OLD_NTL=/đường/dẫn/ntl-cũ để thử thêm nâng cấp và quay lại, với dữ liệu mẫu do bản cũ tạo.
set -euo pipefail
cd "$(dirname "$0")/../dist"
dist=$PWD
sha256sum -c SHA256SUMS
tmp=$(mktemp -d "${TMPDIR:-/tmp}/ntl gói XXXXXX"); trap 'rm -rf "$tmp"' EXIT
tar -xzf ntl-*-linux-x86_64.tar.gz -C "$tmp"
cd "$tmp"/ntl-*
export HOME="$tmp/nhà mới"; mkdir -p "$HOME/.config/opencode"
unset XDG_CONFIG_HOME XDG_STATE_HOME XDG_CACHE_HOME XDG_DATA_HOME
printf '{\n  // của tôi\n  "plugins": ["other"],\n}\n' > "$HOME/.config/opencode/opencode.jsonc"
before=$(cd "$HOME" && find . -type f -exec sha256sum {} + | sort)
bin="$HOME/.local/bin/ntl"
field() { python3 -c 'import json,sys; v=json.load(sys.stdin)
for k in sys.argv[1].split("."): v=v[int(k)] if k.isdigit() else v[k]
print(v)' "$1"; }

find . -type f -printf '%P\n' | grep -v '^MANIFEST.txt$' | LC_ALL=C sort | diff - MANIFEST.txt
for f in ntl scripts/demo.sh scripts/fixture.sh scripts/live_web.py scripts/nhap-khoa.sh; do [ -x "$f" ] || { echo "FAIL $f không chạy được" >&2; exit 1; }; done
if grep -rIlE '/home/[a-z]|ghp_|sk-[A-Za-z0-9]{16}' . | grep -v THIRD_PARTY_LICENSES; then echo "FAIL gói chứa đường dẫn cá nhân hoặc khóa" >&2; exit 1; fi
want=$(python3 -c 'import json; print("ntl", json.load(open("BUILD.json"))["version"])')
[ "$(./ntl --version)" = "$want" ]; echo "PASS $want"
./ntl doctor > "$tmp/doctor.txt" || { cat "$tmp/doctor.txt"; exit 1; }
grep -q '^PASS *sandbox' "$tmp/doctor.txt"; echo "PASS doctor offline"
scripts/nhap-khoa.sh --help | grep -q TUNNEL_ID
scripts/live_v6.py --help >/dev/null; scripts/live_v61.py --help >/dev/null; scripts/soak.py --help >/dev/null; scripts/live_web.py --ntl ./ntl status | grep -q '^think L1=NOT_RUN'; echo "PASS công cụ thử thật chạy được từ gói"
rm -rf "$HOME/.config/ntl" "$HOME/.local" "$HOME/.cache" scripts/__pycache__
scripts/demo.sh ./ntl | grep -q '+    return a + b'; echo "PASS demo đỏ rồi xanh"

if [ -n "${OLD_NTL:-}" ]; then
  "$OLD_NTL" install >/dev/null; echo "PASS cài bản cũ $("$bin" --version)"
  repo="$tmp/dự án"
  scripts/fixture.sh "$repo"
  "$bin" --root "$repo" init --test 'unit=python3 -m unittest discover -s tests' >/dev/null
  task=$("$bin" --root "$repo" --json pack --yes 'sửa calc.py' | field task_id)
fi
./ntl install >/dev/null
[ "$("$bin" --version)" = "$want" ]; echo "PASS cài hoặc nâng cấp lên $want"
./ntl --json install | python3 -c 'import json,sys; assert all(f["action"] == "unchanged" for f in json.load(sys.stdin)["files"])'; echo "PASS cài lại không đổi gì"
if [ -n "${OLD_NTL:-}" ]; then
  [ "$("$bin" --root "$repo" --json status | field task_id)" = "$task" ]; echo "PASS bản mới đọc task của bản cũ"
  packet=$("$bin" --root "$repo" --json more README.md | field packet)
  python3 - "$packet" "$repo/calc.py" > "$tmp/reply.json" <<'PY'
import hashlib, json, re, sys
template = json.loads(re.search(r"MẪU TRẢ LỜI\n```json\n(.*?)\n```", open(sys.argv[1]).read(), re.S)[1])
template["changes"] = [{"path": "calc.py", "old_sha256": hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest(),
                        "diff": "@@ -5,2 +5,2 @@\n     \"\"\"Trả về a + b.\"\"\"\n-    return a + abs(b)\n+    return a + b\n"}]
print(json.dumps(template))
PY
  [ "$("$bin" --root "$repo" --json apply "$tmp/reply.json" | field status)" = DONE ]; echo "PASS bản mới làm xong task của bản cũ"
  "$OLD_NTL" install >/dev/null
  [ "$("$bin" --root "$repo" --json status | field status)" = DONE ]; echo "PASS quay lại $("$bin" --version), vẫn đọc được task"
  ./ntl install >/dev/null
fi
plugin="$HOME/.config/opencode/plugins/ntl-web/tui.tsx"
echo "// tôi sửa" >> "$plugin"
"$bin" uninstall >/dev/null
[ -f "$plugin" ] && [ ! -e "$bin" ]; echo "PASS gỡ giữ lại tệp người dùng đã sửa"
rm "$plugin"
./ntl install >/dev/null
mkdir -p "$HOME/.local/share/ntl/browser/chatgpt"; touch "$HOME/.local/share/ntl/browser/chatgpt/đăng nhập"
"$bin" uninstall --purge | grep -q 'browser/chatgpt'
[ -f "$HOME/.local/share/ntl/browser/chatgpt/đăng nhập" ]; echo "PASS gỡ sạch vẫn giữ đăng nhập trình duyệt"
./ntl browser forget --yes >/dev/null
[ ! -e "$HOME/.local/share/ntl/browser/chatgpt" ]; echo "PASS browser forget xóa đăng nhập khi được yêu cầu"

# Cập nhật từ gói cục bộ, trên bản sao của gói trong dist/.
pkg="$tmp/gói"; mkdir "$pkg"; cp "$dist"/ntl-*-linux-x86_64.tar.gz "$dist/SHA256SUMS" "$pkg/"
archive=$(echo "$pkg"/ntl-*.tar.gz)
new=${want#ntl }
versions="$HOME/.local/share/ntl-versions"
refused() { if "$@" > "$tmp/refused.txt" 2>&1; then echo "FAIL không bị từ chối: $*" >&2; exit 1; fi; }
./ntl --json update check "$archive" | python3 -c 'import json,sys; v=json.load(sys.stdin); assert v["checksum"] == "MATCH" and v["signature"] == "MISSING" and v["arch_ok"] and v["glibc_ok"], v'
echo "PASS update check"
refused ./ntl update stage "$archive"; grep -q -- --unsigned "$tmp/refused.txt"; [ ! -e "$versions/$new" ]; echo "PASS gói chưa ký cần --unsigned"
head -c 100000 "$archive" > "$pkg/hỏng.tar.gz"
refused ./ntl update stage --unsigned "$pkg/hỏng.tar.gz"; echo "PASS gói hỏng bị từ chối"
ssh-keygen -q -t ed25519 -N '' -f "$tmp/khóa đúng"; ssh-keygen -q -t ed25519 -N '' -f "$tmp/khóa khác"
./ntl update trust "$tmp/khóa đúng.pub" >/dev/null
ssh-keygen -q -Y sign -n ntl-release -f "$tmp/khóa khác" "$archive"
refused ./ntl update stage --unsigned "$archive"; [ ! -e "$versions/$new" ]; echo "PASS chữ ký sai bị từ chối"
rm "$archive.sig"
ssh-keygen -q -Y sign -n ntl-release -f "$tmp/khóa đúng" "$archive"
old=
if [ -n "${OLD_NTL:-}" ]; then
  old=$("$OLD_NTL" --version); old=${old#ntl }
  if [ "$old" != "$new" ]; then
    mkdir -p "$versions/$old"; cp "$OLD_NTL" "$versions/$old/ntl"; ln -s "$old" "$versions/current"
  else old=; fi
fi
./ntl --json update stage "$archive" | python3 -c 'import json,sys; v=json.load(sys.stdin); assert v["status"] == "STAGED" and v["signature"] == "VALID", v'
./ntl update activate "$new" --yes >/dev/null
[ "$("$versions/current/ntl" --version)" = "$want" ]; echo "PASS stage và activate $new"
if [ -n "$old" ]; then
  ./ntl update rollback --yes >/dev/null
  [ "$("$versions/current/ntl" --version)" = "ntl $old" ]; echo "PASS update rollback về $old"
fi
./ntl uninstall --purge >/dev/null
[ -x "$versions/$new/ntl" ]; echo "PASS gỡ sạch giữ các bản trong ntl-versions"
rm -rf "$versions"
find "$HOME" -depth -type d -empty -delete
[ "$before" = "$(cd "$HOME" && find . -type f -exec sha256sum {} + | sort)" ]; echo "PASS gỡ sạch, cấu hình có sẵn còn nguyên"
