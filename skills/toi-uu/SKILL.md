---
name: toi-uu
description: Tìm chỗ chậm hoặc tốn bộ nhớ và cải thiện mà không đổi hành vi
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "tối ưu, tăng tốc, chạy chậm, quá chậm, bị chậm, cải thiện hiệu năng, hiệu năng, optimize performance, improve performance, giảm bộ nhớ, tốn bộ nhớ"
  ntl/needs: "read, patch, test"
---
# Tối ưu

## Đầu vào
Chỗ chậm, cỡ dữ liệu, mức mong muốn.

## Các bước
1. `project_summary`; `run_named_test` để có mốc đúng trước khi đổi.
2. `find_symbol`, `search_text`, `read_slice` theo đường chạy nóng, kể cả nơi gọi trong vòng lặp.
3. Tìm nguyên nhân lớn nhất trước: độ phức tạp (vòng lặp lồng, tìm tuyến tính lặp lại), truy vấn N+1, đọc hay tính lại cùng một thứ, sao chép và cấp phát thừa. Nêu ước lượng theo n.
4. `set_plan`, rồi `propose_patch` một thay đổi mỗi lần, giữ nguyên kết quả, thứ tự và lỗi.
5. `apply_approved_patch`, `run_named_test`, `git_diff`.

## Điều kiện dừng
Test vẫn xanh và nút thắt đã bỏ. Số đo chỉ nêu khi test thật sự in ra; còn lại ghi là ước lượng. Không còn gì đáng làm thì nói thế.

## Ví dụ
Lọc trùng bằng `x in list` trong vòng lặp: đổi sang set cho tra cứu, vẫn giữ list cho thứ tự; từ O(n²) còn O(n).

## Tình huống bị từ chối
"Bỏ kiểm tra đầu vào cho nhanh": từ chối đổi an toàn lấy tốc độ khi chưa chứng minh nó là nút thắt; đề nghị kiểm một lần ở biên.
