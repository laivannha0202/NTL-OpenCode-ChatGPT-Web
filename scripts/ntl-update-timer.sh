#!/usr/bin/env bash
# Optional user timer; launch fallback remains independent. Does not switch the updater on.
set -euo pipefail
[[ $# == 1 && ($1 == enable || $1 == disable) ]] || { echo 'Cách dùng: bash ntl-update-timer.sh enable|disable' >&2; exit 2; }
ctl() { timeout --kill-after=2 15 systemctl --user "$@"; }
ctl show-environment >/dev/null 2>&1 || { echo 'Không có systemd user bus; dùng trigger khi mở ntl go.' >&2; exit 1; }
unit=ntl-stable-update
root=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
owns='# Managed by ntl-update-timer.sh'
if [[ $1 == disable ]]; then
  for f in "$root/$unit.service" "$root/$unit.timer"; do
    if [[ -L $f || (-e $f && $(head -n1 -- "$f") != "$owns") ]]; then echo "Không sửa unit không thuộc NTL: $f" >&2; exit 1; fi
  done
  ctl disable --now "$unit.timer"
  rm -f -- "$root/$unit.service" "$root/$unit.timer"
  ctl daemon-reload
  exit
fi
ntl=$HOME/.local/share/ntl-versions/current/ntl
[[ -x $ntl ]] || { echo 'Chưa có ntl-managed current/ntl' >&2; exit 1; }
mkdir -p -- "$root"
for f in "$root/$unit.service" "$root/$unit.timer"; do
  if [[ -L $f || (-e $f && $(head -n1 -- "$f") != "$owns") ]]; then echo "Không sửa unit không thuộc NTL: $f" >&2; exit 1; fi
done
umask 077
work=$(mktemp -d "$root/.ntl-timer.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
# Quote systemd patterns, not shell words. Escape both % specifiers and $ variable substitution.
quote() {
  local v=$1
  [[ $v != *$'\n'* && $v != *$'\r'* ]] || exit 2
  v=${v//\\/\\\\}; v=${v//\"/\\\"}; v=${v//%/%%}
  printf '"%s"' "$v"
}
oc=$(command -v opencode || :)
path=/usr/local/bin:/usr/bin:/bin
if [[ $oc == /* ]]; then path=$(dirname -- "$oc"):$path; fi
{
  printf '%s\n' "$owns" '[Unit]' 'Description=Kiểm bộ NTL stable cục bộ' '[Service]' 'Type=oneshot' 'TimeoutStartSec=240' 'UMask=0077'
  printf 'ExecStart=:%s --json update tick\n' "$(quote "$ntl")"
  printf 'Environment=%s\n' "$(quote "PATH=$path")"
  for v in XDG_CONFIG_HOME XDG_STATE_HOME XDG_DATA_HOME; do
    if [[ ${!v:-} == /* ]]; then printf 'Environment=%s\n' "$(quote "$v=${!v}")"; fi
  done
} > "$work/$unit.service"
{
  printf '%s\n' "$owns" '[Unit]' 'Description=Lịch kiểm bộ NTL stable' '[Timer]' \
    'OnCalendar=*:0/15' 'Persistent=true' 'RandomizedDelaySec=120' 'WakeSystem=false' '[Install]' 'WantedBy=timers.target'
} > "$work/$unit.timer"
for suffix in service timer; do mv -fT -- "$work/$unit.$suffix" "$root/$unit.$suffix"; done
ctl daemon-reload
ctl enable --now "$unit.timer"
ctl is-active "$unit.timer"
