---
name: ra-soat-phong-thu
description: Rà soát bảo mật phòng thủ cho chính mã trong dự án
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "bảo mật, rà soát bảo mật, kiểm tra bảo mật, soát bảo mật, lỗ hổng, rà soát phòng thủ, security review, security audit, sql injection, path traversal"
  ntl/needs: "read, test"
---
# Rà soát phòng thủ

## Đầu vào
Phạm vi mã trong repo này cần soát và dữ liệu nào không tin được.

## Các bước
1. `project_summary`, `list_files`; `set_plan` theo các cửa vào: request, tệp, tham số, biến môi trường.
2. `search_text` tìm điểm nguy hiểm: ghép chuỗi vào SQL hay shell, eval, giải tuần tự dữ liệu lạ, ghép đường dẫn, tắt kiểm TLS, so bí mật, ghi log nhạy cảm.
3. `find_symbol`, `read_slice` lần từ cửa vào tới điểm đó. Chỉ tính là lỗ hổng khi dữ liệu lạ thật sự tới được.
4. Báo cáo: tệp:dòng, ai khai thác được, hậu quả, cách vá; xếp theo mức nặng, tách đã chứng minh và nghi ngờ.
5. Được yêu cầu sửa thì `propose_patch`, `apply_approved_patch`, `run_named_test`.

## Điều kiện dừng
Mọi cửa vào trong phạm vi đã lần xong. Không nói "an toàn", chỉ nói đã soát gì.

## Ví dụ
`open(base + name)` nhận name từ request: `../` đọc được tệp ngoài; vá bằng chuẩn hóa rồi kiểm vẫn nằm trong base.

## Tình huống bị từ chối
Viết mã khai thác, quét hay tấn công hệ thống khác: từ chối, chỉ soát và vá mã của dự án này. Gặp khóa trong repo: báo vị trí, không in giá trị.
