# Dùng V6.2.2 trên Linux

Chỉ dùng `ntl go` hoặc `ntl-oc` sau khi [cài bộ đã kiểm](update.vi.md). Không dùng `opencode` thường để thử NTL: server dùng chung không có rào mạng. Không cần OMP.

## Lần đầu trên máy

1. `ntl opencode-check` phải trả READY. Nếu không, chạy `ntl doctor`; đừng chuyển sang provider khác để thử.
2. `ntl setup`, tự đăng nhập trong cửa sổ riêng. Dùng plugin và tunnel đã cấp quyền; xem [tunnel.vi.md](tunnel.vi.md) nếu chưa có. Không cần mở thêm quyền.
3. `ntl go auto` từ dự án. Xem phạm vi trước khi đồng ý. Nếu TUI hiện dòng ghép, nhập dòng đó vào chat mới trống. Mã hết hạn sau ba phút. Không đưa mã vào URL hay log.

## Mỗi ngày

```sh
cd dự-án
ntl go            # chế độ dùng gần nhất ở repo này. Chọn sẵn: ntl go auto, ntl go think
```

`/models` phân biệt **GPT Web Free Auto** và **GPT Web Free Think**. Bản release từ chối Think trước khi lấy khay hay ghép thẻ vì host chưa chứng minh lựa chọn cho tin đó. Không gửi lại bằng Auto. Nếu muốn đổi, chọn Auto, xem lại nội dung và tệp trước khi chủ động gửi.

- Mỗi chế độ là một đoạn chat, một việc, một worktree và một bản vá riêng. Think không biết bạn đã nói gì với Auto. Muốn chuyển tiếp thì tự viết lại phần cần thiết.
- Đổi chế độ khi một yêu cầu đang chạy: yêu cầu đó vẫn đi hết ở chế độ cũ. Lựa chọn mới có tác dụng từ câu sau.
- `AUTO_DEFAULT_REQUESTED`: dùng mặc định trang; chế độ thực UNKNOWN. Ghép tự động chỉ chuyển dòng mời nếu host có thể mở chat mới và nhận diện đúng tài khoản. Không có thẻ thì ghép theo hướng dẫn trong TUI.
- `WAITING_FOR_THINK`: kể cả đã ghép hoặc có xác nhận trong bảy ngày, NTL không xác minh được Think cho đúng tin. Không gửi bằng Auto. Muốn dùng mặc định, hủy và tự chọn Auto trong `/models`.
- Khi mất đăng nhập, tự đăng nhập lại đúng hồ sơ. Nếu trạng thái `DELIVERY_UNKNOWN`, đối soát trước; xem `/ntl-report`, không gửi lại để thử.
- Khi thoát, NTL giữ nguyên cửa sổ không chứng minh được quyền sở hữu từng thẻ. Không đóng tunnel mượn.

## Ví dụ: sửa giao diện từ ảnh

Chụp màn hình vào clipboard, trong OpenCode bấm Ctrl+V cho tới khi thấy `[Image 1]`, rồi gõ:

```text
Ảnh là trang chủ ở điện thoại. Menu tràn ra ngoài và chữ quá nhạt. Sửa CSS cho vừa màn hình 390 px, không đổi nội dung, chạy lại test rồi tóm tắt.
```

Dưới câu trả lời có tệp đã đổi, kết quả test và chỗ giữ bản vá. Xem lại: `/ntl-report`. Đưa vào dự án: `/ntl-take`, đọc diff, rồi gõ đúng dòng lệnh nó in ra.

## Trong OpenCode

| Muốn | Làm |
| --- | --- |
| Gửi ảnh, PDF | Ctrl+V hoặc thả tệp. Không được thì `/ntl-paste` |
| Xem, thêm, bỏ tệp sắp gửi | `/ntl-files`, `/ntl-files add ảnh.png`, `/ntl-files remove all` |
| Tệp trong khay được chọn khi còn ở chế độ kia | `/ntl-files use` để gửi chúng cho chế độ đang chọn |
| Câu trả lời, test, diff của chế độ đang chọn | `/ntl-report` |
| Đưa bản vá vào cây chính | `/ntl-take`. Cây chính đã đổi thì test chạy lại trên bản ghép trước khi ghi |
| Hai việc cùng sửa một tệp | `/ntl-take` báo `CONFLICT`. Xem cả hai rồi chọn: thêm `--prefer` |
| Hủy | Esc hai lần |
| Ghép lại khi đoạn chat đã mất | `/ntl-pair` trong lúc yêu cầu đang chờ |
| Có gì không ổn | `/ntl-modes`, `/ntl-doctor live`, rồi [recovery.vi.md](recovery.vi.md) |

Nhiều dự án: mở mỗi dự án một terminal. Mặc định hai yêu cầu chạy cùng lúc, thừa thì xếp hàng. Đổi: `ntl settings parallel 3`.

## Quản lý

```sh
ntl dashboard start            # trang quản trị trên máy này, không bắt buộc
ntl profile list               # đổi tài khoản thủ công: profiles.vi.md
ntl cost                       # cách ly của lần mở gần nhất
ntl clean                      # xóa worktree của việc đã xong
ntl tunnel stop                # ngắt mọi đường vào máy
ntl browser close              # đóng Brave của NTL, giữ đăng nhập
```

Gõ `opencode` như thường vẫn là OpenCode của bạn, với provider của bạn, và **không** được `ntl` bảo vệ chi phí. Chỉ `ntl go` và `ntl open` có lớp đó.

Không hạ bản khi còn phiên, tunnel đang làm việc hoặc kết quả cần đối soát. [Cập nhật và quay lui](update.vi.md). [Ma trận cũ V6.2](v6-2-matrix.md) không phải biên bản của V6.2.1.

## Một lượt đi và về

```text
ntl go: src/resume.rs::go → src/guard.rs::open (rào mạng, lease, OpenCode standalone)
  OpenCode: plugin/ntl-web/server.ts → HTTP loopback → src/web_host.rs::Host::serve
  Rust: src/relay.rs::queue → thẻ src/relay.html hỏi next qua tunnel-client / src/mcp.rs::call_tool
  ChatGPT Web: ui/message nếu đủ điều kiện → công cụ MCP trong phạm vi → submit_reply
  Rust: src/relay.rs::reply → lưu kết quả → src/web_host.rs::Host::wait → OpenCode
```

`open_relay` ghép thẻ, không phải xác nhận chế độ. `relay_sent` nhận biên nhận giao tin, không phải câu trả lời. Chỉ áp bản vá vào cây chính sau khi xem và duyệt.

Đo thụ động khi tự kiểm khóa máy hoặc mất mạng: `scripts/device_watch.py --seconds 720 > thiet-bi.jsonl`. Công cụ không khóa, ngắt mạng hoặc cho máy ngủ. Trạng thái đường truyền vật lý không chứng minh đã kết nối với dịch vụ.
