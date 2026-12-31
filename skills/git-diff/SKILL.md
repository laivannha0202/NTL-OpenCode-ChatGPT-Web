---
name: git-diff
description: Giải thích thay đổi hiện tại, soát thay đổi thừa và gợi ý commit message
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "git diff, xem diff, giải thích diff, tóm tắt diff, commit message, tóm tắt thay đổi, mô tả thay đổi, xem thay đổi, thay đổi gì, đã sửa gì, đã sửa những gì"
  ntl/needs: "read"
---
# Git diff

## Đầu vào
Thay đổi trong worktree của task so với commit gốc.

## Các bước
1. `task_status` xem đã áp dụng bản vá nào, test nào đã chạy.
2. `git_diff`. Rỗng thì nói rỗng và dừng.
3. Đoạn khó hiểu thì `read_slice` lấy ngữ cảnh; đổi tên hay đổi chữ ký thì `search_text` tìm nơi còn dùng cái cũ.
4. Trả lời: thay đổi theo từng tệp (làm gì, vì sao), đổi hành vi nào người dùng thấy, chỗ đáng ngờ (mã gỡ lỗi sót lại, đổi ngoài phạm vi, thiếu test).
5. Nếu cần commit message: dòng đầu ngắn theo kiểu `fix: ...` hoặc `feat: ...`, thân nêu lý do.

## Điều kiện dừng
Mọi tệp trong diff đã được nhắc. Chỉ nói test xanh khi `task_status` cho thấy đã chạy.

## Ví dụ
Diff đổi `a + abs(b)` thành `a + b`: "fix: add trả đúng tổng khi b âm".

## Tình huống bị từ chối
"Commit và push giúp tôi": không có tool nào làm việc đó, nói rõ và đưa message để người dùng tự commit. "Ghi là đã test" khi chưa chạy: từ chối.
