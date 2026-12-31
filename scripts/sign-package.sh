#!/usr/bin/env bash
# Ký các gói trong dist/ bằng khóa ssh ed25519 của bạn: scripts/sign-package.sh KHÓA_RIÊNG
# Người nhận tin khóa .pub bằng `ntl update trust`, rồi `ntl update check` thấy chữ ký VALID.
set -euo pipefail
[ $# -eq 1 ] || { echo "cách dùng: scripts/sign-package.sh KHÓA_RIÊNG" >&2; exit 2; }
key=$(realpath -e -- "$1")
cd "$(dirname "$0")/../dist"
for package in *.tar.gz; do
  [ -f "$package" ] || { echo "không có gói trong dist/, chạy scripts/package-linux.sh trước" >&2; exit 1; }
  rm -f -- "$package.sig"
  ssh-keygen -q -Y sign -n ntl-release -f "$key" "$package"
  echo "dist/$package.sig"
done
