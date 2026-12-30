#!/usr/bin/env bash
# Tạo một repo Git thử từ fixtures/sum. Dùng: scripts/fixture.sh THƯ_MỤC_MỚI
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
to=${1:?cần đường dẫn thư mục mới}
[ ! -e "$to" ] || { echo "$to đã tồn tại" >&2; exit 1; }
cp -r "$here/fixtures/sum" "$to"
git -C "$to" init -q -b main
git -C "$to" add -A
git -C "$to" -c user.name=ntl -c user.email=ntl@localhost -c core.hooksPath=/dev/null commit -qm base
