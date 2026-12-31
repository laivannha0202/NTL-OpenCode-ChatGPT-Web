# Skill và vòng làm việc

Skill là hướng dẫn cho ChatGPT, không phải quyền. Quyền đọc, ghi và chạy test do Rust quyết định.

```sh
ntl skills list
ntl skills show sua-loi
ntl skills choose "test đang đỏ, tìm nguyên nhân"   # yêu cầu này sẽ được kèm skill nào, vì sao
ntl skills add thư-mục                              # có SKILL.md. --project để chỉ dùng cho repo này
ntl skills disable frontend
ntl skills upgrade thư-mục
ntl skills rollback tên-skill
```

Mỗi yêu cầu nhận nhiều nhất một skill, và OpenCode hiện tên skill đó. Viết `@tên-skill` để tự chọn. Câu hỏi thường không kèm skill nào.

`ntl` từ chối skill có script, symlink, tệp lạ, ký tự ẩn, bí mật, tên trùng, hoặc nội dung đòi bỏ qua quy tắc. Tệp bị sửa sau khi cài thì không được dùng nữa. Skill nằm sẵn trong repo chỉ được liệt kê: repo không tự thêm hướng dẫn được.

## Vòng làm việc

Yêu cầu → chọn skill → ChatGPT đọc mã và chạy test → nêu kế hoạch → vá trong worktree riêng → test → sửa tiếp → báo cáo.

- Tối đa 3 vòng sửa. Dừng sớm khi cùng một lỗi lặp lại, hoặc bản vá đưa mã về trạng thái đã đỏ trước đó.
- OpenCode hiện từng bước theo việc `ntl` đã làm thật. Câu trả lời về một khối, không có stream.
- Mỗi yêu cầu là một tin nhắn Free. Đặt tên phiên, `/compact` và subagent không tốn tin nào.
- Nhiều phiên cùng lúc: tối đa 2 yêu cầu ở ChatGPT, phần còn lại xếp hàng theo thứ tự. Đổi bằng `ntl settings parallel 3`.
- Hai phiên sửa cùng tệp: `/ntl-take` báo `CONFLICT` và giữ cả hai. Xem hai diff, rồi chọn một bản bằng `--prefer`.

## Tự cải tiến ntl

`ntl improve show` và `ntl improve suggest` đọc số đo trên máy này, không gửi đi đâu. Tắt: `ntl settings metrics off`.

`ntl improve workspace thư-mục-mới` tạo một bản sao mã `ntl` an toàn để dùng chính `ntl` sửa nó. Các tệp về quyền, chi phí, khóa, cập nhật và test có sẵn bị khóa. `ntl improve check TASK` chấm bản vá. Không có gì tự cài hay tự push.
