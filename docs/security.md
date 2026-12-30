# Bảo mật

Không tin: mã nguồn, output của test, README, phản hồi của model, tham số MCP. Tin: người dùng Linux hiện tại, binary `ntl`, bản ghi trong `~/.config/ntl`.

| Rủi ro | Cách chặn |
| --- | --- |
| Model tự nới quyền | Root, allowlist, mức ghi nằm ngoài repo, chỉ `ntl init` sửa |
| Thoát worktree | `openat2` với `BENEATH`, `NO_SYMLINKS`. Từ chối hardlink, đường dẫn tuyệt đối, `..`, `.git` |
| Đổi tệp giữa kiểm tra và ghi | So hash lần nữa trên cùng thư mục đã mở, rồi `rename` |
| Sửa test để xanh | Tệp test, CI, `.opencode` bị cấm sửa mặc định |
| Lộ bí mật | Chỉ tệp Git tracked, chặn theo tên và theo nội dung. Output được che trước khi gửi hoặc lưu |
| Mã repo chạy tùy ý | bubblewrap: không mạng, không home, không `.env`, chạy trên bản sao dùng một lần. Không có sandbox thì không chạy test |
| Gọi nhầm phiên MCP | Token 192 bit theo task, lưu dạng hash, hết hạn, mất hiệu lực khi hủy hoặc tạo lại gói |
| Ghi lặp | Receipt theo ID và hash |
| Gửi nhầm sang model khác | Plugin không gọi model. `ntl open` chặn provider và kiểm tra danh sách model trước khi mở |

## Giới hạn cần biết

- Nhận diện bí mật dựa trên mẫu. Khóa có định dạng lạ có thể lọt. Hãy xem danh sách tệp trước khi đồng ý.
- Giữa lần so hash cuối và `rename` còn một khoảng rất ngắn. Tiến trình khác của chính bạn ghi đúng lúc đó có thể bị đè, chỉ trong worktree.
- Sandbox dùng chung kernel. Khi không có cgroup của systemd, RAM chỉ giới hạn theo từng tiến trình.
- Gói gửi ChatGPT chịu chính sách dữ liệu của OpenAI. Free có thể dùng nội dung để huấn luyện nếu bạn chưa tắt.
- Token MCP nằm trong nội dung chat. Ai đọc được đoạn chat và gọi được tunnel đều dùng được token đến khi hết hạn.
- `ntl open` không phát hiện API key OpenAI đã lưu trong OpenCode.
- Tên client MCP do client tự khai, không chứng minh cuộc gọi đến từ tài khoản Free.
