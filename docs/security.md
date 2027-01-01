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
| Tự ghi quá phạm vi | `ntl init` mặc định duyệt từng hash. `ntl go` ở repo mới xin một lần quyền tự áp dụng trong worktree, không bao giờ trong cây chính. `--write auto` có thể giới hạn bằng `--auto-path`. Nội dung đổi sau khi duyệt thì từ chối |
| Test còn chạy khi không ai chờ | Hủy yêu cầu MCP hoặc mất client sẽ kill cả nhóm tiến trình |
| Ghi lặp | Receipt theo ID và hash |
| Tệp đính kèm độc hại | Giải mã trong bubblewrap không mạng, có giới hạn bộ nhớ và thời gian. PDF không chạy JavaScript. Không tải URL nào |
| Skill đòi thêm quyền | Skill chỉ là chữ gửi kèm. Repo không tự thêm được. Quyền do Rust giữ |
| Trang quản trị bị gọi từ web khác | Chỉ 127.0.0.1, kiểm tra `Host` và `Origin`, cookie `SameSite=Strict`, token CSRF, phiên mới chỉ được xem. Quyền bấm nút cấp bằng số 6 chữ số gõ trong terminal, nên không bí mật nào nằm trong URL, lịch sử duyệt web hay tham số dòng lệnh |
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

`ntl open --web` giữ cả hai lớp. Provider duy nhất được phép là `ntl web-host`, nằm trong cùng không gian mạng:

- Chỉ nghe 127.0.0.1, với token ngẫu nhiên cho mỗi lần mở. Kiểm tra `Host`, từ chối mọi yêu cầu có `Origin`. Giới hạn header, thân 64 MiB và thời gian đọc. Không ghi prompt vào nhật ký.
- Tệp đính kèm nhạy cảm như `.env` bị từ chối trước khi gửi. Yêu cầu có vẻ chứa bí mật cũng vậy.
- Câu trả lời của ChatGPT bị gỡ ký tự điều khiển terminal và che chuỗi giống khóa trước khi OpenCode in ra.

`tunnel-client`, trình duyệt và `opencode` mở ngoài `ntl` không được bảo vệ.

## Trình duyệt và tunnel

| Rủi ro | Cách chặn |
| --- | --- |
| Lộ đăng nhập ChatGPT | Profile 0700, không cổng điều khiển, `ntl` không đọc tệp nào trong đó. Từ chối symlink và thư mục của người khác |
| Đóng nhầm trình duyệt của bạn | Chỉ gửi tín hiệu cho tiến trình có đúng `--user-data-dir` của `ntl` |
| Lộ khóa tunnel | Nhập ẩn trên terminal, tệp 0600, chỉ truyền đường dẫn cho tunnel-client. Từ chối admin key |
| tunnel-client bị thay | So SHA-256 mỗi lần chạy |
| Bên gọi MCP vào dự án khác | `serve --web` chỉ phục vụ dự án đang có liên kết, và vẫn đòi token của task |
| Client thử giả làm ChatGPT | `--mock` không bao giờ tạo bằng chứng cho `/models` |
| Bằng chứng cũ dùng cho lượt, chế độ hay tài khoản khác | Lời xác nhận gắn với đúng một lượt, hết hạn sau 7 ngày. Mất ngay khi đăng xuất, đổi tài khoản, đổi tunnel, xóa profile, hoặc khi ChatGPT gửi mã người dùng ẩn danh khác |
| Lẫn đoạn chat | Khi ChatGPT gửi mã hội thoại ẩn danh, câu trả lời chỉ được nhận từ đoạn chat có thẻ, và một đoạn chat chỉ nối một phiên. Chỉ lưu hash |
| Mở nhầm phiên hoặc trộn hội thoại | `ntl go` lọc theo dự án, chế độ, tài khoản và thẻ thật. Phiên mới không bao giờ nhận đoạn chat cũ. Mã mở thẻ dùng một lần, trong 25 phút |
| Liên kết đoạn chat dẫn tới nơi khác | Chỉ nhận từ terminal, đúng dạng `https://chatgpt.com/c/<id>`, không query hay fragment. Tệp 0600, không vào nhật ký, không in ra. Bỏ khi thẻ sang đoạn chat khác |
| Gửi trùng | Không rõ đã gửi chưa thì không gửi lại. Bị từ chối thì chỉ gửi khi bạn bấm. OpenCode tự thử lại cùng một yêu cầu thì nhận lại đúng lượt cũ |
| Thẻ của đoạn chat khác gửi hộ | Chỉ thẻ thật, rảnh, ở Auto. Mỗi yêu cầu chỉ một thẻ nhận được, một lần. Đoạn chat mới giữ token riêng của lượt đó và không được tính là bằng chứng về chế độ |
| Skill dẫn ra tệp khác | `read_slice` với `skill:` chỉ đọc được tệp trong `references/` của đúng skill đi kèm yêu cầu, đúng nội dung lúc bạn cài |
| OpenCode chết giữa lượt | Nhân Linux nhả khóa của nó, lượt bị hủy ở lần gọi kế tiếp, test dừng, token mất hiệu lực |
| Hai phiên sửa cùng một tệp | Mỗi phiên một worktree. `report` ghi `CONFLICT` và không in lệnh merge |
| Dự án bị thu hồi tin cậy lúc tool đang chạy | Kết quả về sau đó bị giữ lại, tool mới bị từ chối |

## Giới hạn cần biết

- Dòng ghép điền sẵn nằm trong địa chỉ của cửa sổ `ntl` mở, nên chương trình khác của cùng user thấy được nó tới khi dùng. Mã đó dùng một lần, hết hạn sau 25 phút, và chỉ mở thẻ cho đúng phiên đang chờ.
- Câu trả lời của ChatGPT nằm không mã hóa trong `~/.local/state/ntl`, tệp 0600, tối đa 7 ngày.
- Với `--web`, bằng chứng một lượt thật chỉ nói có client MCP không mang nhãn thử đã trả lời. Việc đó là ChatGPT, gói Free và đúng chế độ là do bạn xác nhận.
- Mã mở thẻ và token của lượt nằm trong đoạn chat. Ai đọc được đoạn chat và gọi được tunnel của bạn thì dùng được chúng đến khi lượt kết thúc.
- Tiến trình khác chạy dưới tài khoản Linux của bạn đọc được khóa tunnel và profile trình duyệt.
- Nhận diện bí mật dựa trên mẫu. Khóa có định dạng lạ có thể lọt. Hãy xem danh sách tệp trước khi đồng ý.
- Giữa lần so hash cuối và `rename` còn một khoảng rất ngắn. Tiến trình khác của chính bạn ghi đúng lúc đó có thể bị đè, chỉ trong worktree.
- Sandbox dùng chung kernel. Khi không có cgroup của systemd, RAM chỉ giới hạn theo từng tiến trình.
- Gói gửi ChatGPT chịu chính sách dữ liệu của OpenAI. Free có thể dùng nội dung để huấn luyện nếu bạn chưa tắt.
- Token MCP nằm trong nội dung chat, clipboard và tệp gói 0600. Ai đọc được nó và gọi được tunnel đều dùng được đến khi hết hạn.
- `ntl` không xóa clipboard, vì lúc đó có thể đã là nội dung khác của bạn.
- Tên client MCP do client tự khai, không chứng minh cuộc gọi đến từ tài khoản Free. `--attest-free` chỉ ghi lời của bạn, cho đúng bằng chứng bạn đã xem, và hết hạn sau tối đa 30 phút.
- Bằng chứng MCP nằm trong tệp của chính bạn. Tiến trình khác chạy dưới tài khoản Linux này sửa được nó.
- Lệnh shell bạn tự gõ trong OpenCode có thể nhờ dịch vụ khác của máy, ví dụ `systemd-run --user`, chạy ngoài network namespace.
