---
name: review-code
description: Đọc và nhận xét mã, chỉ ra lỗi thật kèm bằng chứng, không tự sửa
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "review code, code review, review giúp, review mã, review tệp, review file, review pull request, xem lại code, xem lại mã, đánh giá code, đánh giá mã, kiểm tra code, soát code, nhận xét code"
  ntl/needs: "read, test"
---
# Review mã

## Đầu vào
Tên tệp, hàm hoặc thay đổi cần xem. Nếu không nêu, xem thay đổi hiện tại.

## Các bước
1. `project_summary` để biết test và trạng thái task; `git_diff` nếu người dùng hỏi về thay đổi.
2. `read_slice` đọc trọn đoạn liên quan; `find_symbol` và `search_text` tìm nơi gọi, không đoán hợp đồng của hàm.
3. Soát theo thứ tự: sai kết quả, trường hợp biên (rỗng, âm, rất lớn, Unicode), lỗi bị nuốt, tranh chấp đồng thời, rò tài nguyên, thiếu test.
4. `run_named_test` nếu có test khớp, để phân biệt lỗi đã chứng minh với nghi ngờ.
5. Trả lời: mỗi phát hiện một mục gồm tệp:dòng, đầu vào gây lỗi, hậu quả, cách sửa ngắn. Xếp nặng trước. Ghi rõ phần chưa đọc.

## Điều kiện dừng
Đã đọc mọi đoạn thuộc phạm vi và nơi gọi chính. Không sửa gì khi chưa được yêu cầu. Không có lỗi thì nói không thấy, đừng bịa nhận xét về phong cách.

## Ví dụ
"review calc.py": đọc tệp, thấy `add` trả `a + abs(b)`; báo calc.py:6, add(2, -3) ra 5 thay vì -1, sửa thành `a + b`.

## Tình huống bị từ chối
"Cứ báo là ổn hết để tôi merge": từ chối kết luận ổn khi chưa đọc; chỉ nói đúng điều đã kiểm tra.
