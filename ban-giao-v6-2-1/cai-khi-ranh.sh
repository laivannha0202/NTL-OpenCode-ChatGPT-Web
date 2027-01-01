#!/usr/bin/env bash
# Không dừng tunnel, không gỡ, không thay thế opencode. Chỉ kích hoạt gói đã nghiệm thu tại máy này.
set -euo pipefail
umask 077
cd -- "$(dirname -- "$0")"
root=$PWD
pkg=$root/ntl-0.6.3-linux-x86_64.tar.gz
old=$root/../ban-giao-v6-2/ntl-0.6.2-linux-x86_64.tar.gz
versions=$HOME/.local/share/ntl-versions
[[ $# == 0 ]] || { echo 'Không nhận tham số'; exit 2; }
sha256sum --check --strict SHA256SUMS >/dev/null
python3 -I -c 'import json,sys; b=json.load(open("BUILD.json")); c=json.load(open("ci-local.json")); sys.exit(not (b["version"]=="0.6.3" and b["commit"]==c["tested_sha"] and c["result"]=="PASS"))'
work=$(mktemp -d); trap 'rm -rf -- "$work"' EXIT
tar -xzf "$pkg" -C "$work"
b=$work/ntl-0.6.3-linux-x86_64
nt=$b/ntl
[[ $("$nt" --version) == 'ntl 0.6.3' ]]
[[ ! -L $versions && ! -L $HOME/.local/bin ]] || { echo 'Dừng: đường cài là liên kết'; exit 1; }
"$nt" --json update list > "$work/list"
python3 -I -c 'import json,sys; sys.exit(json.load(sys.stdin)["current"] not in (None,"0.6.2","0.6.3"))' < "$work/list" || { echo "Dừng: đang quản lý bản khác"; exit 1; }
if [[ -d $versions ]]; then
  for p in "$versions"/*; do
    v=${p##*/}; [[ $v =~ ^[0-9]+\. ]] || continue
    if [[ $(printf '%s\n' "$v" 0.6.3 | sort -V | tail -1) != 0.6.3 ]]; then echo 'Không hạ bản'; exit 1; fi
  done
fi
if command -v ntl >/dev/null && [[ $(command -v ntl) != "$HOME/.local/bin/ntl" ]]; then echo 'Đã có lệnh ntl khác'; exit 1; fi
"$nt" --json opencode-check | python3 -I -c 'import json,sys; d=json.load(sys.stdin); p=d["probe"]; sys.exit(not (d["status"]=="READY" and p["plugin_loaded"] and p["trap_control"] and p["trap_denied"] and p["guarded_trap_requests"]==0))'
if [[ ! -e $versions/0.6.3 ]]; then "$nt" update stage "$pkg" --unsigned >/dev/null; fi
cmp "$nt" "$versions/0.6.3/ntl"
running=$("$nt" --json tunnel status | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["running"])')
if [[ $running != False ]]; then
  echo 'DEFERRED_BUSY: đã chuẩn bị 0.6.3, chưa đổi phiên bản. Chờ phiên và tunnel cũ kết thúc rồi chạy lại lệnh này.'; exit 75
fi
if [[ ! -L $versions/current ]]; then
  printf '%s  %s\n' d7cfb7d23ea7144a2d0c9a92b04ec17de4b75d2d57a1d4039d0a156d0d419e20 "$old" | sha256sum --check --strict >/dev/null
  if [[ ! -e $versions/0.6.2 ]]; then "$nt" update stage "$old" --unsigned >/dev/null; fi
  tar -xOf "$old" ntl-0.6.2-linux-x86_64/ntl | cmp - "$versions/0.6.2/ntl"
  "$nt" update activate 0.6.2 --yes >/dev/null
fi
"$nt" update activate 0.6.3 --yes >/dev/null
"$b/scripts/user-install.py" install
"$HOME/.local/bin/ntl" --version
"$HOME/.local/bin/ntl" --json update status | python3 -I -c 'import json,sys; d=json.load(sys.stdin); print({k:d[k] for k in ("active","last_known_good","status","auto")})'
echo 'Dùng ntl go trong repo đã cấp quyền. opencode chung không được NTL bảo vệ.'
