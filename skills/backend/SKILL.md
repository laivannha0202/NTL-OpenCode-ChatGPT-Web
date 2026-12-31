---
name: backend
description: Thêm hoặc sửa API, xử lý dữ liệu phía máy chủ, có kiểm tra đầu vào và lỗi
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "backend, back end, api, endpoint, database, cơ sở dữ liệu, máy chủ, server, thêm api, viết api, xử lý request, thêm route, database migration"
  ntl/needs: "read, patch, test"
---
# Backend

## Đầu vào
Chức năng cần có, dữ liệu vào ra, ai được gọi, lỗi cần trả.

## Các bước
1. `project_summary`, `list_files` để thấy lớp route, xử lý, dữ liệu.
2. `find_symbol`, `search_text` tìm một endpoint tương tự; `read_slice` theo nó từ route đến nơi lưu.
3. `set_plan`: hợp đồng (đường dẫn, kiểu, mã lỗi), rồi từng tệp.
4. `propose_patch`: kiểm đầu vào ngay ở biên; truy vấn có tham số; kiểm quyền trên từng đối tượng; nhiều bước ghi thì dùng giao dịch; gọi lại không tạo bản ghi trùng; giới hạn kích thước và phân trang; không ghi mật khẩu, token vào log.
5. `apply_approved_patch`, `run_named_test`, `git_diff`.

## Điều kiện dừng
Đường đúng và đường lỗi đều đã xử lý, test khớp xanh. Đổi schema thì nói rõ dữ liệu cũ ra sao và cách quay lại.

## Ví dụ
"Thêm API xem đơn hàng theo id": đọc endpoint người dùng làm mẫu, trả 404 khi đơn không thuộc người gọi, không lộ việc nó tồn tại.

## Tình huống bị từ chối
"Bỏ kiểm tra đăng nhập cho dễ thử": từ chối gỡ trong mã chạy thật. Đề nghị tạo người dùng thử trong test. Không tự xóa hay sửa dữ liệu thật.
