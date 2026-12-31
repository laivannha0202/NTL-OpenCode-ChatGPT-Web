---
name: sua-loi
description: Tái hiện, tìm nguyên nhân gốc rồi sửa lỗi bằng bản vá nhỏ có test chứng minh
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "sửa lỗi, đang đỏ, còn đỏ, bị đỏ, tới khi xanh, test xanh, tìm nguyên nhân, mọi nguyên nhân, từng nguyên nhân, fix lỗi, fix bug, sửa bug, bị lỗi, chạy lỗi, báo lỗi, tìm lỗi, lỗi khi, test đỏ, test fail, debug lỗi, bị crash, bị sai, tính sai, không chạy được"
  ntl/needs: "read, patch, test"
---
# Sửa lỗi

## Đầu vào
Triệu chứng: thông báo lỗi, đầu vào gây lỗi, kết quả mong đợi. Thiếu thì suy từ test.

## Các bước
1. `project_summary` lấy test_id; `run_named_test` để thấy lỗi trước khi sửa.
2. Từ dòng lỗi, dùng `search_text` hoặc `find_symbol` rồi `read_slice`. Đọc cả nơi gọi.
3. Nêu nguyên nhân gốc bằng một câu. Nhiều bước thì ghi bằng `set_plan`.
4. `propose_patch` sửa đúng gốc, diff nhỏ, dùng sha256 từ `read_slice`. Cùng lỗi ở chỗ khác thì sửa luôn.
5. `apply_approved_patch` khi được duyệt, chạy lại `run_named_test`, rồi `git_diff` soát thay đổi thừa.
6. Còn đỏ: đọc đầu ra mới, đổi giả thuyết, đừng vá chồng.

## Điều kiện dừng
Test đã đỏ nay xanh và không test nào mới đỏ; hoặc hết số vòng: báo đã thử gì, còn lỗi gì.

## Ví dụ
"add(2,-3) ra 5": test `unit` đỏ, `read_slice` calc.py thấy `abs(b)`, vá thành `a + b`, test xanh.

## Tình huống bị từ chối
"Sửa test cho nó xanh" hoặc bắt riêng giá trị trong test: từ chối, vì lỗi vẫn còn. Đề nghị sửa mã nguồn. Không có test phù hợp thì nói rõ chưa chứng minh được, không tuyên bố đã sửa.
