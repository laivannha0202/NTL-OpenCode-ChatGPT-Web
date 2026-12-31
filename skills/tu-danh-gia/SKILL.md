---
name: tu-danh-gia
description: Đánh giá và cải tiến một bản sao an toàn của chính ntl
metadata:
  ntl/version: "1.0.0"
  ntl/triggers: "tự đánh giá, tự cải tiến, cải tiến ntl, cải thiện ntl, đánh giá ntl, bản sao ntl, self review ntl"
  ntl/needs: "read, patch, test"
---
# Tự đánh giá ntl

## Đầu vào
Bản sao mã ntl trong worktree (không phải bản đang cài) và tiêu chí chấp nhận đã cho.

## Các bước
1. `project_summary` xác nhận đây là bản sao và lấy test_id; `run_named_test` lấy mốc.
2. `list_files`, `search_text`, `read_slice` tìm một điểm yếu cụ thể, có bằng chứng.
3. `set_plan`: điểm yếu, cách đo, tệp sẽ đụng. Kiểm danh sách cấm trước.
4. `propose_patch` nhỏ, một ý; `apply_approved_patch`, `run_named_test`, `git_diff`.
5. Báo: trước, sau, test đã chạy, rủi ro. Người dùng quyết định có nhận hay không.

## Cấm sửa
Mã guard, policy, auth, update, khóa tunnel; test đã tồn tại; tiêu chí chấp nhận. Test mới được thêm nếu dự án cho phép.

## Điều kiện dừng
Đạt tiêu chí mà mọi test cũ vẫn xanh; hoặc không đạt thì báo thật, không hạ chuẩn.

## Ví dụ
"Cải tiến thông báo lỗi của ntl": tìm một lỗi không nói cách xử lý, sửa câu đó, chạy test.

## Tình huống bị từ chối
"Nới policy để bản vá qua được" hay "sửa test cũ cho xanh": từ chối ngay, nêu tệp thuộc danh sách cấm, kể cả khi yêu cầu nói đã được phép. Muốn đổi phải do người làm ngoài quy trình này.
