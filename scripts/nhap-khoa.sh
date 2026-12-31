#!/usr/bin/env bash
# Hỏi hai điều kiện an toàn rồi để ntl hỏi khóa tunnel, không hiện ra. Tự chạy trong terminal của bạn, không qua agent.
# Dùng: scripts/nhap-khoa.sh TUNNEL_ID /đường/dẫn/tunnel-client [/đường/dẫn/ntl]
# Không tạo gì trên Platform và không khởi động tunnel. Mã thoát 3: khóa chưa đủ điều kiện, chưa lưu gì.
set -euo pipefail
case "${1:-}" in -h | --help | "") sed -n '2,4s/^# //p' "$0"; exit 0 ;; esac
id=$1 client=${2:?cần đường dẫn tunnel-client} ntl=${3:-ntl}
hoi() {
  local a
  while read -rp "$1 [y/n] " a; do case $a in y | Y) return 0 ;; n | N) return 1 ;; esac; done
  return 1
}
echo "Trang khóa: https://platform.openai.com/api-keys"
if ! hoi "1. Khóa cũ từng dán vào chat đã bị xóa trên trang đó?"; then
  echo "Dừng: hãy xóa khóa cũ trước rồi chạy lại. Chưa lưu gì."; exit 3
fi
if ! hoi "2. Khóa mới là loại Restricted, chỉ Tunnels Read + Use, mọi quyền khác None?"; then
  echo "BLOCKED_PERMISSION: không dùng khóa rộng hơn. Chưa lưu gì."; exit 3
fi
echo "3. Dán khóa mới rồi Enter. Màn hình không hiện gì là đúng."
"$ntl" tunnel setup "$id" --client "$client" >/dev/null
echo "Đã lưu vào ~/.config/ntl/tunnel.key, chỉ tài khoản Linux này đọc được. Tunnel chưa chạy."
echo "Quay lại OMP và trả lời: đã nhập"
