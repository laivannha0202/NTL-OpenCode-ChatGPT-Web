# Đường suy luận V5

Tài liệu đọc ngày 2026-12-30. OpenCode 2.6.7, tunnel-client 0.0.23. Bản trước: [v4-transport.md](v4-transport.md).

Kết quả với ChatGPT thật từ V5.1: [v5-1-matrix.md](v5-1-matrix.md). Phần dưới là trạng thái của V5.

**Trạng thái: có đường gửi và nhận bằng giao diện công khai, đã chạy trọn với host giả. Chưa có lượt nào với ChatGPT thật.** Vì vậy `/models` thật chưa có Auto hay Think. `ntl open --web` chỉ thêm một chế độ sau khi chính chế độ đó có lượt thật đi và về.

## Khác V4 ở đâu

V4 để ngỏ hai câu hỏi. Câu đầu đã có trả lời: ngày 2026-12-30, chủ repo báo tài khoản Free của mình **có** *Add custom MCP server* và *Tunnel* ở chatgpt.com/plugins (`user_observed`). Help Center vẫn chỉ nêu [Business, Enterprise và Edu](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt). Quyền này có thể bị rút lại bất cứ lúc nào.

## Một lượt

```mermaid
sequenceDiagram
    participant O as OpenCode
    participant W as ntl web-host
    participant M as ntl mcp serve --web
    participant K as Thẻ NTL trong đoạn chat
    participant C as ChatGPT
    O->>W: yêu cầu của người dùng
    W->>W: tạo task, ghi lượt vào tệp 0600
    K->>M: relay_next
    M-->>K: yêu cầu, giao đúng một lần
    K->>C: ui/message
    C->>M: đọc tệp, vá, test
    C->>M: submit_reply
    M-->>W: câu trả lời
    W-->>O: câu trả lời, một khối
```

OpenCode và `web-host` ở trong không gian mạng chỉ có loopback. `mcp serve` chạy sau tunnel-client, ở ngoài. Hai bên chỉ gặp nhau qua tệp trạng thái.

## Từng khả năng

| | Khả năng | Cách làm | Kết quả ngày 2026-12-31 |
| --- | --- | --- | --- |
| A | Mở profile, đăng nhập còn khi mở lại | `ntl setup`, `ntl browser open` | Mở thật: PASS. Đăng nhập: USER_CONFIRMED. Còn đăng nhập sau khi mở lại: có với trang fixture, chưa được xác nhận với ChatGPT |
| B | ChatGPT nhận yêu cầu từ OpenCode | `ui/message` từ thẻ | Fixture PASS. Thật BLOCKED, chưa có tunnel |
| C | Xác nhận chế độ | Người dùng nhìn và báo: `ntl modes --trial auto --saw auto` | Không có cách độc lập. Không tìm thấy trường chế độ nào trong `ui/message`, tool call hay MCP Events |
| D | Câu trả lời về đúng phiên | Tool `submit_reply` | Fixture PASS. Thật BLOCKED |
| E | ChatGPT gọi tool Rust | Secure MCP Tunnel | Fixture PASS với tunnel-client thật. Thật BLOCKED |
| F | Hủy, hỏi tiếp, phục hồi | Lượt có token riêng, giao một lần | Fixture PASS. Thật BLOCKED |

## Điều khoản

[Điều khoản sử dụng](https://openai.com/policies/terms-of-use/), hiệu lực 2026-01-01, cấm “Automatically or programmatically extract data or Output” và cấm lách hạn mức. `ntl` áp dụng như sau:

- Không đọc trang, cookie, lưu lượng hay API nội bộ của ChatGPT. Trình duyệt không có cổng điều khiển.
- Câu trả lời chỉ về khi ChatGPT tự gọi một tool mà người dùng đã cài và cho phép. Đó là cơ chế [tool của plugin](https://developers.openai.com/plugins/build/chatgpt-ui).
- Mỗi tin do một yêu cầu người dùng vừa gõ. Không có hàng đợi, không tự gửi lại, không tự đổi chế độ khi hết hạn mức.

[INFERENCE] Cách này nằm trong giao diện công khai, nhưng tài liệu không nói rõ OpenAI có chấp nhận dùng thẻ để nối ChatGPT với chương trình khác hay không. Nếu bạn không chắc, đừng dùng `--web`. Luồng dán tay vẫn hoạt động.

## Điều chỉ thử thật mới biết

1. ChatGPT có cho thẻ gửi `ui/message` mà không cần bấm không. [Đặc tả](https://github.com/modelcontextprotocol/ext-apps/blob/main/specification/2026-01-26/apps.mdx) ghi “Host MAY request user consent”. Nếu bị từ chối, thẻ hiện nút **Gửi**.
2. Think có giữ nguyên cho các tin do thẻ gửi không.
3. Thẻ có tiếp tục chạy khi đoạn chat dài ra hay tab bị ẩn không.
4. ChatGPT hỏi duyệt bao nhiêu lần cho `submit_reply` và các tool ghi.

## MCP Events

[MCP Events](https://developers.openai.com/plugins/build/mcp-events) không được dùng. Nó cần webhook HTTPS từ máy bạn và chạy trong “eligible ChatGPT conversations”. Tài liệu cũng yêu cầu không đưa chỉ dẫn vào nội dung sự kiện, mà yêu cầu của người dùng chính là chỉ dẫn. Nó cũng không trả câu trả lời về, nên vẫn cần `submit_reply`.

## Hai điều đo được ở OpenCode và tunnel-client

- OpenCode tự gửi lại nhiều lần khi lỗi nằm trong luồng SSE đã mở. Vì vậy `web-host` báo lỗi bằng mã 400 trước khi mở luồng, hoặc bằng chữ sau đó. Yêu cầu lặp nhập vào lượt đang có.
- tunnel-client đưa từng yêu cầu một cho server stdio (`pkg/mcpclient/serialized_forwarding_transport.go`). Vì vậy thẻ chỉ chờ 1,5 giây mỗi lần, và không chờ khi ChatGPT đang làm một lượt.
