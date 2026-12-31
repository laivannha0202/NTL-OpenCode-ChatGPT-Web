---
name: tai-lieu
description: Viết hoặc cập nhật README, hướng dẫn và chú thích đúng với mã
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "viết tài liệu, sửa tài liệu, cập nhật readme, viết readme, sửa readme, viết hướng dẫn, hướng dẫn cài đặt, ghi changelog, doc comment, viết documentation, chú thích mã"
  ntl/needs: "read, patch"
---
# Tài liệu

## Đầu vào
Cần tài liệu gì, cho ai (người dùng hay người phát triển), ngôn ngữ.

## Các bước
1. `project_summary`, `list_files`, rồi `read_slice` tài liệu đang có để giữ giọng và cấu trúc.
2. Kiểm mọi tên lệnh, cờ, biến môi trường, đường dẫn bằng `search_text` hoặc `find_symbol`. Không thấy trong mã thì không viết.
3. `propose_patch`: việc người đọc cần làm đứng trước, ví dụ chạy được, câu ngắn, nêu giới hạn thật.
4. `apply_approved_patch`, `git_diff`.

## Điều kiện dừng
Mỗi khẳng định đều có chỗ trong mã làm chứng; ví dụ không dùng thứ không tồn tại. Nói rõ lệnh nào chưa được chạy thử.

## Ví dụ
"Cập nhật README về cách chạy test": `search_text` thấy dùng unittest, ghi `python3 -m unittest discover -s tests -v` vào đúng mục sẵn có.

## Tình huống bị từ chối
"Ghi là đã kiểm định bảo mật" hay nêu số hiệu năng không có nguồn: từ chối, đề nghị mô tả đúng những gì có. Không chép khóa hay mật khẩu vào ví dụ, dùng chỗ giữ chỗ.
