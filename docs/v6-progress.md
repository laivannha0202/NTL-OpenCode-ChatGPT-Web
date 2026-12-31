# Tiến độ V6

Nhánh `feat/v6-opencode`, nền `53a0265` (V5.2 trên main). Chưa phát hành, chưa đẩy lên remote.

- Mã của 4 P0 và 8 P1 đã xong. Trạng thái và phần còn thiếu của từng mục: [v6-matrix.md](v6-matrix.md).
- Lần CI cục bộ: `docs/ci-local.json`. Đối chiếu: `python3 scripts/check_report_v6.py --ci`.

## Còn phải thử với người thật

1. Ngủ máy trên 5 phút khi `ntl go` đang mở, rồi gửi một yêu cầu.
2. Hai tài khoản ChatGPT thật, và khóa trong keyring thật.
3. Một người chưa từng dùng tự ghép ở repo mới.
4. Đoạn chat trên 50 lượt, đóng trình duyệt rồi mở lại.
5. `scripts/live_v6.py --ntl ./ntl --mode think read`.

Trước khi phát hành: tạo khóa ký chính thức (`scripts/sign-package.sh`), và quyết định có đưa nhánh vào main hay không.
