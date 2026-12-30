# Nối ChatGPT với ntl qua Secure MCP Tunnel

Lệnh dưới đây đã chạy với tunnel-client 0.0.23 và một control plane giả trên localhost. **Chưa chạy với tunnel thật của OpenAI hay với ChatGPT.**

## Trước khi bắt đầu

Bạn cần tự kiểm tra hai quyền. Thiếu một trong hai thì dừng và dùng MANUAL.

1. Mở <https://chatgpt.com/plugins>, bấm **+**. Phải có **Add custom MCP server**.
2. Mở <https://platform.openai.com/settings/organization/tunnels>. Tạo tunnel cần Tunnels **Read + Manage**. Nếu trang đòi thanh toán, dừng lại.

Tunnel phải gắn với đúng workspace ChatGPT bạn đang dùng, không chỉ với tổ chức trên Platform.

Tạo một runtime key giới hạn Tunnels **Read + Use**. Không dùng admin key.

## Cài tunnel-client

```sh
cd "$(mktemp -d)"
curl -fsSLO https://github.com/openai/tunnel-client/releases/download/v0.0.23/tunnel-client-v0.0.23-linux-amd64.zip
echo "efec9415c4a565f569d93cb535782428bf53d0ec9566afbb80a352e8525c192f  tunnel-client-v0.0.23-linux-amd64.zip" | sha256sum -c
unzip tunnel-client-*.zip tunnel-client
install -m 755 tunnel-client ~/.local/bin/
```

## Thử trên repo mồi

```sh
ntl probe start      # in root, mcp_command và packet
```

Dùng `mcp_command` vừa in ra:

```sh
tunnel-client init --sample sample_mcp_stdio_local --profile ntl --tunnel-id tunnel_… \
  --mcp-command '"/home/TÊN/.local/bin/ntl" --root "/home/TÊN/.local/state/ntl/probe/repo" mcp serve'
read -rs CONTROL_PLANE_API_KEY && export CONTROL_PLANE_API_KEY   # không hiện, không vào lịch sử shell
tunnel-client doctor --profile ntl --explain
tunnel-client run --profile ntl
```

Giữ dấu nháy kép quanh đường dẫn có dấu cách. Profile chỉ lưu tên biến, không lưu khóa.

1. Trong ChatGPT: Plugins → **+** → **Add custom MCP server** → Connection **Tunnel**, chọn tunnel, đặt tên `ntl`.
2. Dán nội dung tệp `packet` vào một đoạn chat Free, gửi, và tự duyệt các xác nhận của ChatGPT.
3. Khi ChatGPT báo chờ duyệt: `ntl --root ~/.local/state/ntl/probe/repo approve <hash>`, rồi bảo nó tiếp tục.
4. `ntl probe check`. `bait_returned` là PASS nghĩa là bên gọi đã đọc tệp mồi, vì giá trị đó không nằm ở nơi khác. `complete: true` nghĩa là mọi bước xảy ra trong đúng lượt này, trên một kết nối.

Prompt đã có sẵn mã `ping`. Mã dùng một lần, trong 30 phút, và chỉ cho lượt đó. Mất kết nối giữa chừng thì lượt mất giá trị xác minh: `ntl probe start` lại.

`ntl` không biết ai đã gọi. Để ghi lời xác nhận của bạn, trong 30 phút đó:

```sh
ntl --root ~/.local/state/ntl/probe/repo doctor --live     # in ra lệnh --attest-free kèm mã bằng chứng
```

Chạy đúng lệnh được in. Kết quả ghi là `user_observed`, hết hạn cùng lượt, và mất hiệu lực khi có thêm bước mới, khi hủy, hay khi đăng xuất. `ntl probe revoke` thu hồi ngay.

## Dùng với dự án thật

Mỗi profile phục vụ một dự án. Chạy lại `init` với `--profile` khác và `--root` của dự án, rồi `/ntl-mcp yêu cầu`.

Mặc định mỗi bản vá cần `/ntl-approve hash`. Để tự áp dụng trong worktree nhưng chỉ ở một thư mục: `ntl init --write auto --auto-path docs`.

## Khi hỏng

| Hiện tượng | Kiểm tra |
| --- | --- |
| `C.tunnel FAIL` trong `ntl doctor --live` | `tunnel-client doctor --profile ntl --explain` |
| Tunnel không hiện trong ChatGPT | Tunnel chưa gắn workspace, hoặc thiếu Tunnels **Use** |
| ChatGPT gọi mà không thấy gì | `tunnel-client run` phải đang chạy |
| `UNAUTHORIZED` | Token hết hạn sau một giờ hoặc đã bị hủy. `ntl cancel`, `ntl resume`, dán prompt mới |
| Mất mạng sau khi ghi | Bảo ChatGPT gọi lại cùng `request_id`. `ntl` trả kết quả cũ, không ghi lần hai |
| Test dài hơn 100 giây | Tunnel giới hạn 120 giây mỗi yêu cầu. Chia nhỏ test |

## Thu hồi và gỡ

1. `ntl cancel` thu hồi token và lượt xác minh của task.
2. Ctrl+C `tunnel-client run`, rồi `unset CONTROL_PLANE_API_KEY`.
3. Xóa runtime key và tunnel trên Platform. Xóa plugin `ntl` trong ChatGPT.
4. `rm ~/.config/tunnel-client/ntl.yaml ~/.local/bin/tunnel-client`

`ntl` không cài dịch vụ nền nào cho tunnel.
