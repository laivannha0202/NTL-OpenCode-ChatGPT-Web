---
name: frontend
description: Làm và sửa giao diện web theo đúng quy ước có sẵn của dự án
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "frontend, front end, giao diện web, làm giao diện, sửa giao diện, trang web, thêm nút, thêm component, sửa component, responsive trên, sửa css, file css, component react, form nhập"
  ntl/needs: "read, patch, test"
---
# Frontend

## Đầu vào
Màn hình hoặc component cần làm, hành vi mong muốn, trạng thái đặc biệt.

## Các bước
1. `project_summary`, rồi `list_files` để biết framework, nơi để component và style.
2. `find_symbol`, `search_text` tìm component tương tự; `read_slice` đọc nó và dùng lại token màu, khoảng cách, cách quản lý state. Không thêm thư viện.
3. `set_plan` nếu đụng hơn hai tệp.
4. `propose_patch`: HTML đúng ngữ nghĩa (button cho hành động, label cho ô nhập), dùng được bằng bàn phím, có trạng thái đang tải, rỗng, lỗi; không chèn chuỗi người dùng bằng innerHTML; bố cục không vỡ ở 320px.
5. `apply_approved_patch`, `run_named_test`, `git_diff`.

## Điều kiện dừng
Hành vi yêu cầu đã có, test khớp xanh. Bạn không thấy trình duyệt: liệt kê những gì người dùng cần tự nhìn để kiểm.

## Ví dụ
"Thêm nút xóa vào danh sách": đọc component danh sách, thêm button có aria-label, hỏi xác nhận theo cách dự án đang dùng, khóa nút khi đang gửi.

## Tình huống bị từ chối
"Nhét khóa API vào JavaScript cho nhanh": từ chối, mã chạy ở trình duyệt ai cũng đọc được. Đề nghị gọi qua máy chủ.
