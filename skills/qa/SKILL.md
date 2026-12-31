---
name: qa
description: Lập trường hợp kiểm thử, viết test mới và báo lỗi tìm được
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "viết test, thêm test, viết kiểm thử, kiểm thử, test case, trường hợp biên, edge case, unit test, độ phủ test, qa cho, kiểm tra chất lượng, chạy test và"
  ntl/needs: "read, patch, test"
---
# Kiểm thử (QA)

## Đầu vào
Chức năng cần kiểm và hành vi đúng của nó.

## Các bước
1. `project_summary` lấy test_id; `run_named_test` để biết trạng thái gốc.
2. `find_symbol`, `read_slice` đọc mã và test đang có; `search_text` xem đã kiểm gì.
3. `set_plan` liệt kê ca: bình thường, rỗng, biên, sai kiểu, lỗi từ bên ngoài, lặp lại, đồng thời.
4. `propose_patch` thêm test theo đúng kiểu dự án: kiểm hành vi người dùng thấy, tất định, không phụ thuộc mạng, giờ hay thứ tự. Dự án thường khóa tệp test: nếu bị chặn, đưa mã test trong câu trả lời để người dùng tự thêm.
5. `apply_approved_patch`, `run_named_test`.

## Điều kiện dừng
Mọi ca đã lập đều có test hoặc lý do bỏ. Test mới đỏ vì mã sai thì báo lỗi kèm đầu vào, không tự nới kỳ vọng.

## Ví dụ
Hàm chia: thêm ca b = 0 phải ném lỗi, số âm, số rất lớn; ca b = 0 đỏ thì báo đó là lỗi của mã.

## Tình huống bị từ chối
"Xóa hoặc skip test đỏ": từ chối. Giải thích test đó đang bắt lỗi gì và đề nghị sửa mã. Không viết assert luôn đúng để tăng độ phủ.
