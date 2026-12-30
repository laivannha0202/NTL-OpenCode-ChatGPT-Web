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
| Gọi nhầm phiên MCP | Token 192 bit theo task, lưu dạng hash. Hết hạn sau 1 giờ hoặc 300 lần gọi, mất hiệu lực khi hủy hoặc tạo lại gói |
| Tự ghi quá phạm vi | Mặc định duyệt từng hash. `--write auto` có thể giới hạn bằng `--auto-path`. Nội dung đổi sau khi duyệt thì từ chối |
| Test còn chạy khi không ai chờ | Hủy yêu cầu MCP hoặc mất client sẽ kill cả nhóm tiến trình |
| Ghi lặp | Receipt theo ID và hash |
| Gửi nhầm sang model khác | Plugin không gọi model. `ntl open` có hai lớp độc lập, xem dưới |

## `ntl open`

1. **Profile riêng.** Config, data, state, cache của OpenCode nằm trong `~/.local/state/ntl/opencode/free`. Biến môi trường theo danh sách cho phép, nên khóa API, `OPENCODE_*` và proxy bị bỏ. Config dự án bị tắt. Policy chặn mọi provider, integration, web search và MCP. OpenCode chạy server riêng, không dùng dịch vụ nền có sẵn.
2. **Không có mạng.** Cả cây tiến trình nằm trong network namespace của bubblewrap, chỉ có loopback riêng. Lớp này không phụ thuộc OpenCode đọc cấu hình thế nào, nên plugin tự gọi mạng cũng không ra được.

Trước khi mở, `ntl` thử namespace, kiểm tra phiên bản và hỏi chính OpenCode đã khóa có model nào không. Mọi câu hỏi này chạy không có mạng, tối đa 45 giây và 1 MiB. Sai một điều thì thoát với `COST_GUARD_UNVERIFIED`.

`ntl open --chatgpt` cần mạng nên chỉ có lớp 1, với kho đăng nhập riêng và provider `openai`. Nó chỉ mở khi:

- Danh sách đăng nhập đọc được trọn vẹn và có đúng một mục: OpenAI, OAuth. Trường thiếu, kiểu lạ, hai tài khoản, hay một khóa của bất kỳ nhà cung cấp nào đều bị từ chối.
- Profile không có `opencode.json` hay plugin lạ, vì chúng có thể đổi địa chỉ nhận yêu cầu.
- Bạn thêm `--credits-off`.

Trong phiên đó `/connect` bị khóa, nên không thêm được API key sau khi kiểm tra. Danh sách đăng nhập được hỏi không kèm policy: OpenCode giấu mọi đăng nhập mà policy cấm kết nối, nên hỏi kèm policy sẽ bỏ sót.

`ntl auth` là đường quản trị riêng với tham số cố định. Nó xem và gỡ được đăng nhập của profile bị từ chối, nhưng không mở phiên, không nhận model, prompt hay `--server`. Khóa được gỡ khi không có mạng. Đăng xuất ChatGPT có mạng, để OpenCode thu hồi quyền ở OpenAI.

`ntl` không phân biệt được đăng nhập Codex kiểu cũ với Sign in with ChatGPT, vì `auth list` gọi cả hai là `oauth`. `ntl auth login` chỉ dùng cách mới.

`tunnel-client`, trình duyệt và `opencode` mở ngoài `ntl` không được bảo vệ.

## Giới hạn cần biết

- Nhận diện bí mật dựa trên mẫu. Khóa có định dạng lạ có thể lọt. Hãy xem danh sách tệp trước khi đồng ý.
- Giữa lần so hash cuối và `rename` còn một khoảng rất ngắn. Tiến trình khác của chính bạn ghi đúng lúc đó có thể bị đè, chỉ trong worktree.
- Sandbox dùng chung kernel. Khi không có cgroup của systemd, RAM chỉ giới hạn theo từng tiến trình.
- Gói gửi ChatGPT chịu chính sách dữ liệu của OpenAI. Free có thể dùng nội dung để huấn luyện nếu bạn chưa tắt.
- Token MCP nằm trong nội dung chat, clipboard và tệp gói 0600. Ai đọc được nó và gọi được tunnel đều dùng được đến khi hết hạn.
- `ntl` không xóa clipboard, vì lúc đó có thể đã là nội dung khác của bạn.
- Tên client MCP do client tự khai, không chứng minh cuộc gọi đến từ tài khoản Free. `--attest-free` chỉ ghi lời của bạn, cho đúng bằng chứng bạn đã xem, và hết hạn sau tối đa 30 phút.
- Bằng chứng MCP nằm trong tệp của chính bạn. Tiến trình khác chạy dưới tài khoản Linux này sửa được nó.
- Lệnh shell bạn tự gõ trong OpenCode có thể nhờ dịch vụ khác của máy, ví dụ `systemd-run --user`, chạy ngoài network namespace.
