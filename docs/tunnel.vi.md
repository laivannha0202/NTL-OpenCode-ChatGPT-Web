# Nối ChatGPT với ntl qua Secure MCP Tunnel

Các lệnh dưới đây đã chạy với tunnel-client 0.0.23 thật, trên control plane giả và với tunnel thật của OpenAI. Phần nào ChatGPT thật đã gọi tới: [v5-1-matrix.md](v5-1-matrix.md).

## Kiểm tra quyền trước

1. `ntl setup`, đăng nhập, rồi `ntl browser open --plugins`. Bấm **+**. Phải có **Add custom MCP server**, và trong Connection có **Tunnel**. Ghi lại bằng `ntl setup --custom-mcp tunnel`. Thiếu thì dừng, dùng luồng dán tay.
2. Trong cùng cửa sổ, mở <https://platform.openai.com/settings/organization/tunnels>. Nếu trang đòi thẻ hay thanh toán, dừng lại.

## Tạo tunnel và khóa

Bạn tự làm trên Platform. `ntl` không tạo gì ở đó.

1. Tạo tunnel tên `ntl`. Cần quyền Tunnels **Read + Manage**. Gắn nó với tổ chức cá nhân **và** workspace ChatGPT cá nhân.
2. Tạo một [API key](https://platform.openai.com/settings/organization/api-keys) loại **Restricted**, chỉ Tunnels **Read + Use**. Mọi quyền khác để None. Không giới hạn được thì dừng lại.

Khóa đã dán vào chat, email hay issue coi như lộ: xóa nó và tạo khóa mới.

## Cài tunnel-client

```sh
cd "$(mktemp -d)"
curl -fsSLO https://github.com/openai/tunnel-client/releases/download/v0.0.23/tunnel-client-v0.0.23-linux-amd64.zip
echo "efec9415c4a565f569d93cb535782428bf53d0ec9566afbb80a352e8525c192f  tunnel-client-v0.0.23-linux-amd64.zip" | sha256sum -c
unzip tunnel-client-*.zip tunnel-client
install -m 755 tunnel-client ~/.local/bin/
```

## Lưu và chạy

```sh
ntl tunnel setup tunnel_…     # hỏi khóa trên terminal, không hiện ra, không vào lịch sử shell
ntl tunnel start
ntl tunnel status             # cần ready: true và openai_answers có 200 hoặc 204
```

Muốn được hỏi từng điều kiện an toàn trước khi dán khóa: `scripts/nhap-khoa.sh tunnel_… /đường/dẫn/tunnel-client`.

`ready` do tunnel-client tự báo và vẫn là true khi OpenAI từ chối khóa. Vì vậy `ntl tunnel start` chỉ báo xong sau khi OpenAI đã nhận khóa. `polled_at` là lần cuối OpenAI trả lời khi client hỏi việc. Dán đúng một lần: hai khóa dính liền bị từ chối.

Khóa nằm trong `~/.config/ntl/tunnel.key`, quyền 0600. Chỉ tunnel-client được cho biết đường dẫn. Nó không nằm trên dòng lệnh, trong biến môi trường hay trong nhật ký. Lần sau `ntl open --web` tự chạy tunnel.

## Tạo plugin trong ChatGPT

Làm khi `ntl tunnel status` báo `ready: true`.

1. `ntl browser open --plugins`, bấm **+**, **Add custom MCP server**.
2. Tên `ntl`. Connection: **Tunnel**, chọn tunnel vừa tạo. Authentication: không.
3. Đọc cảnh báo, đồng ý, **Create as a plugin**. Danh sách tool phải có `ping`, `open_relay` và `submit_reply`.
4. Cài plugin. **Đừng bật cho phép mọi thao tác.**

Sau khi nâng cấp `ntl`, bấm **Refresh** ở plugin này để ChatGPT đọc lại danh sách tool.

## Dùng

```sh
cd dự-án
ntl init --test 'unit=python3 -m unittest discover -s tests'
ntl open --web --trial auto
```

1. Chọn model trong `/models` rồi gõ yêu cầu. OpenCode hiện một dòng `@ntl Gọi open_relay với code …`.
2. Trong cửa sổ ChatGPT, mở đoạn chat mới, chọn chế độ, dán dòng đó và gửi. Việc này làm một lần cho mỗi phiên OpenCode.
3. Thẻ NTL hiện ra và gửi yêu cầu. Câu trả lời về OpenCode. Các yêu cầu sau chỉ cần gõ ở OpenCode. Giữ đoạn chat đó mở.
4. Nhìn xem ChatGPT đã chạy chế độ nào, rồi `ntl modes --trial auto --saw auto`, trong 30 phút sau lượt đó. Từ đó `ntl open --web` có chế độ này trong `/models`, kèm nhãn `MODE_USER_CONFIRMED`, trong 7 ngày.

Làm tương tự với `--trial think`, sau khi bật Think trong đoạn chat.

Từ lần thứ hai: `ntl go auto` hoặc `ntl go think` trong dự án. Nó mở lại đúng phiên đã ghép, nên không có bước 1 đến 4.

Repo thêm bằng `ntl go` từ V6.2 tự áp dụng trong worktree. Repo thêm bằng `ntl init`, hoặc từ bản trước, thì mỗi bản vá cần `/ntl-approve hash`, rồi bảo ChatGPT tiếp tục. OpenCode hiện lệnh duyệt ngay trong lượt. Để tự áp dụng trong worktree riêng: `ntl init --write auto`, giới hạn thêm bằng `--auto-path docs`. Repo gốc không bao giờ bị ghi. `/ntl-report` in lệnh `git apply` để bạn tự đưa vào.

Auto và Think là hai đoạn chat riêng. Chọn model trong `/models` chỉ đưa yêu cầu tới đoạn chat đã nối cho chế độ đó. `ntl` không đổi được chế độ trên web, nên đừng đổi chế độ trong đoạn chat đã nối.

Repo mồi để thử trọn đường này mà không đụng dự án thật: `scripts/live_web.py --help`.

## Chỉ dùng WEB_MCP, không qua OpenCode

`ntl probe start` tạo repo mồi và in `mcp_command` cho một dự án:

```sh
tunnel-client init --sample sample_mcp_stdio_local --profile ntl --tunnel-id tunnel_… \
  --mcp-command '"/home/TÊN/.local/bin/ntl" --root "/home/TÊN/.local/state/ntl/probe/repo" mcp serve'
tunnel-client run --profile ntl --control-plane.api-key file:$HOME/.config/ntl/tunnel.key
```

Dán tệp `packet` vào một đoạn chat, duyệt hash khi được hỏi, rồi `ntl probe check`. `bait_returned` là PASS nghĩa là bên gọi đã đọc tệp mồi. `ntl` không biết ai đã gọi. Để ghi lời xác nhận của bạn trong 30 phút đó, chạy lệnh do `ntl doctor --live` in ra. `ntl probe revoke` thu hồi ngay.

## Khi hỏng

| Hiện tượng | Kiểm tra |
| --- | --- |
| `BLOCKED_PERMISSION` khi `ntl tunnel start` | Khóa thiếu Tunnels **Read + Use**, hoặc thuộc tổ chức khác (403). Đừng chọn All để thử |
| `BLOCKED` có mã 401 hoặc 404 | 401: khóa sai hoặc đã xóa. 404: tunnel không thuộc tổ chức của khóa |
| Tunnel không hiện trong ChatGPT | Tunnel chưa gắn workspace cá nhân |
| Thẻ không hiện sau khi dán | Plugin chưa cài, hoặc cần Refresh. Gõ `@` và chọn `ntl` |
| `CHỜ THẺ` trong OpenCode | Đoạn chat đã ghép không trả lời trong 20 giây. Đưa nó lên trước trong cửa sổ ChatGPT của `ntl` và cuộn tới thẻ. Yêu cầu còn ở trên máy và tự gửi một lần khi thẻ trở lại |
| `CẦN GHÉP LẠI` | Sau 2 phút vẫn không thấy thẻ. Mở lại đoạn chat cũ vẫn được. Nếu nó đã mất thì dán mã mới vào một đoạn chat mới |
| Không muốn tìm lại đoạn chat | `ntl go auto --save-chat` một lần. Chỉ nhận địa chỉ `https://chatgpt.com/c/…` bạn dán vào terminal |
| Thẻ báo mất kết nối, hay gặp sau khi máy ngủ | Mở OpenCode bằng `ntl go` hoặc `ntl open --web`: nó tự thay tunnel đã điếc. Hoặc `ntl tunnel start`. Thẻ tự nối lại |
| Mở lại đoạn chat mà thẻ đứng im | Cuộn lên tới thẻ: ChatGPT chỉ chạy thẻ đang nhìn thấy. Vẫn đứng im thì bấm **Refresh** ở plugin rồi tải lại trang. Vẫn vậy thì gõ yêu cầu ở OpenCode và dán dòng mới vào chính đoạn chat đó |
| `USER_ACTION_REQUIRED` | ChatGPT không nhận tin tự động. Bấm nút Gửi trong thẻ |
| `DELIVERY_UNKNOWN` | Không rõ tin đã vào đoạn chat chưa. Có rồi thì chờ. Chưa có thì Esc và gõ lại. `ntl` không tự gửi lại |
| `REMOTE_CANCEL_UNKNOWN` | Bạn đã hủy trên máy, ChatGPT có thể còn viết. Bấm Dừng trên web, rồi bấm nút trong thẻ để nhận yêu cầu mới |
| ChatGPT trả lời trên web mà OpenCode vẫn chờ | ChatGPT không gọi `submit_reply`. Nhắn trong đoạn chat đó: `@ntl gọi submit_reply với câu trả lời vừa rồi` |
| Lỡ đóng đoạn chat có thẻ | Mở lại đoạn chat đó là đủ. Đã xóa thì gõ yêu cầu mới, OpenCode in mã mới cho một đoạn chat mới |
| `BUSY` khi mở thẻ | Đoạn chat đó đã nối với phiên hoặc chế độ khác. Mở đoạn chat mới |
| OpenCode báo hết thời gian chờ | Xem cửa sổ ChatGPT. Hết hạn mức thì chờ, `ntl` không đổi chế độ hay gửi lại |
| `UNAUTHORIZED`, `STALE` | Lượt cũ đã xong hoặc bị hủy. Gõ yêu cầu mới ở OpenCode |
| Test dài hơn 100 giây | Tunnel giới hạn 120 giây mỗi yêu cầu. Chia nhỏ test |

## Ngắt và gỡ

1. `ntl tunnel stop` ngắt ngay. ChatGPT không gọi được máy này nữa.
2. `ntl tunnel forget` ngắt và xóa khóa trên máy.
3. Tự xóa runtime key và tunnel trên Platform, và plugin `ntl` ở chatgpt.com/plugins.

`ntl` không cài dịch vụ nền. Tunnel dừng khi bạn dừng nó hoặc tắt máy.

## Chi phí

Không thấy tài liệu [Secure MCP Tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) nêu phí. `ntl` ghi UNKNOWN. Khóa chỉ có quyền Tunnels thì không gọi được API suy luận.
