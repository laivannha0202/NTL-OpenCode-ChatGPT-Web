#!/usr/bin/env bash
# U05/U09: thử hai bộ thật trong HOME tạm, chữ ký thử, không có mạng ngoài. Không cài vào tài khoản.
set -euo pipefail
umask 077
root=$(cd -- "$(dirname -- "$0")" && pwd)
old=$(realpath -e "${1:-$root/../ban-giao-v6-2/ntl-0.6.2-linux-x86_64.tar.gz}")
new=$(realpath -e "${2:-$root/ntl-0.6.3-linux-x86_64.tar.gz}")
if [[ ${NTL_TEST_ISOLATED:-} != 1 ]]; then
  oc=$(realpath -e "$(command -v opencode)")
  exec env -i NTL_TEST_ISOLATED=1 PATH="$(dirname "$oc"):/usr/bin:/bin" LANG=C.UTF-8 bwrap --die-with-parent --unshare-net --unshare-pid --dev-bind / / --proc /proc -- /bin/bash "$root/thu-nguon.sh" "$old" "$new"
fi
[[ $(grep -c : /proc/net/dev) == 1 ]]
work=$(mktemp -d); trap 'rm -rf -- "$work"' EXIT
export HOME="$work/home"
mkdir "$HOME" "$work/feed" "$work/owner"
cd "$work"
tar -xzf "$new" -C owner
nt=$work/owner/ntl-0.6.3-linux-x86_64/ntl
versions=$HOME/.local/share/ntl-versions
ssh-keygen -q -t ed25519 -N '' -f signer
expect(){ python3 -I -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get(sys.argv[1])==sys.argv[2] else d.get("message") or d.get("status") or "FAIL")' "$@"; }
"$nt" --json update stage "$old" --unsigned | expect status STAGED
"$nt" --json update activate 0.6.2 --yes | expect current 0.6.2
[[ $("$versions/current/ntl" --version) == 'ntl 0.6.2' ]]
echo 'PASS active A: 0.6.2'
bash "${nt%/*}/scripts/ntl-release-feed.sh" "$work/feed" "$new" "$nt" "$work/signer" >/dev/null
"$nt" update trust "$work/signer.pub" >/dev/null
"$nt" update feed "$work/feed" >/dev/null
"$nt" --json update tick | expect status AUTO_OFF
"$nt" update auto on >/dev/null
"$nt" update pin >/dev/null
"$nt" --json update tick | expect status PINNED
"$nt" update pin --clear >/dev/null
echo 'PASS off, pin, unpin'
# This invokes the timer entry point. The 0.6.2 CLI did not ship an automatic updater.
"$nt" --json update tick | expect status SWITCHED
active=$versions/current/ntl
cmp "$nt" "$active"
[[ $("$active" --version) == 'ntl 0.6.3' ]]
"$active" --json update contract | python3 -I -c 'import json,sys; sys.exit(json.load(sys.stdin)!=json.load(open("feed/stable.json"))["contract"])'
cmp "${nt%/*}/schema/response.v1.schema.json" "$versions/current/schema/response.v1.schema.json"
"$active" --json update tick | expect status NOT_DUE
"$active" --json opencode-check | python3 -I -c 'import json,sys; d=json.load(sys.stdin); p=d["probe"]; sys.exit(not (d["status"]=="READY" and p["plugin_loaded"] and p["trap_control"] and p["trap_denied"] and p["guarded_trap_requests"]==0))'
echo 'PASS active B: bundle, schema, standalone guard and cadence'
"$active" --json update rollback --yes | expect current 0.6.2
[[ $("$active" --version) == 'ntl 0.6.2' ]]
echo 'PASS rollback: 0.6.2; UPDATE_LOCAL_FIXTURE only'
