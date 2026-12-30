# Đường suy luận V4: hợp đồng đã kiểm tra

Đọc ngày 2026-12-30. OpenCode 2.6.7, tunnel-client 0.0.23. Bản trước: [v3-transport.md](v3-transport.md).

**Kết luận: `OPENCODE_INITIATED_UNAVAILABLE`, chưa kiểm chứng được cho cả Auto và Think.** Khác V3: tài liệu OpenAI có hai cách chính thức để một MCP server làm ChatGPT chạy một lượt mới trong đoạn chat đang mở. Cả hai cần tài khoản thêm được custom MCP server, và chưa cách nào được thử với tài khoản thật.

## Hai chiều

```mermaid
flowchart LR
    O[OpenCode] -->|"chưa có đường đã kiểm chứng"| C[ChatGPT Web Free]
    C -->|"tools/call qua Secure MCP Tunnel"| N[ntl mcp serve]
    N -->|"kết quả tool"| C
    N -->|"/ntl-status, tự cập nhật"| O
    C -->|"câu trả lời: người dùng Copy, /ntl-apply"| O
```

## Trả lời từng câu

| Câu hỏi | Trả lời | Bằng chứng |
| --- | --- | --- |
| OpenCode mở được lượt vào phiên Web Free không? | Chưa có đường nào đã kiểm chứng. Hai hướng cần thử ở dưới | [chatgpt-ui](https://developers.openai.com/plugins/build/chatgpt-ui), [mcp-events](https://developers.openai.com/plugins/build/mcp-events) |
| Chọn và xác nhận Auto, Think theo từng lượt? | Không tìm thấy trường chế độ trong `ui/message`, MCP Events hay `tools/call`. Người dùng tự bấm Think trong ô nhập | [Free FAQ](https://help.openai.com/en/articles/9275245-chatgpt-free-tier-faq) |
| Text, stream trả về? | `ui/message` trả `{}`, không trả câu trả lời. Muốn có câu trả lời, ChatGPT phải tự gọi một tool. Không có stream chữ | [Đặc tả MCP Apps](https://github.com/modelcontextprotocol/ext-apps/blob/main/specification/2026-01-26/apps.mdx) |
| Tool call? | Có hợp đồng và chạy qua tunnel. Mới thử với control plane giả | `scripts/tunnel_test.py` |
| Hủy? | ChatGPT hủy được một lần gọi tool. Không tìm thấy cách để `ntl` hủy lượt của ChatGPT | Như trên |
| Hỏi tiếp? | Trong cùng đoạn chat, do người dùng gửi. Phải @ lại plugin nếu cần tool | [Help Center](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt) |
| Danh tính, gói tài khoản? | Giao thức không cho biết. `ntl` chỉ ghi `user_observed` | `src/evidence.rs` |
| Chi phí? | Lượt web theo gói. Phí của tunnel: không thấy tài liệu nêu, để UNKNOWN | [Tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) |

## Hai hướng cần thử

| | Giao diện MCP App, `ui/message` | MCP Events |
| --- | --- | --- |
| Cách chạy | Một thẻ giao diện của `ntl` mở trong đoạn chat, hỏi `ntl` xem OpenCode có yêu cầu mới không, rồi gửi yêu cầu đó thành tin nhắn. ChatGPT gọi tool và nộp câu trả lời bằng tool | Người dùng nhờ ChatGPT theo dõi một sự kiện. `ntl` gửi webhook, ChatGPT chạy lượt theo chỉ dẫn đã đặt trước |
| Giới hạn đã ghi | Host được quyền từ chối tin nhắn. Tab ChatGPT phải mở. Chưa rõ có cần người dùng bấm mỗi lần | “eligible ChatGPT conversations”, chạy trên cloud. Tài liệu nêu Streamable HTTP, và yêu cầu không đưa chỉ dẫn vào nội dung sự kiện |
| Chọn Auto, Think | Không | Không |
| Điều kiện | Custom MCP server và tunnel | Như bên cạnh, thêm quyền gửi HTTPS ra ngoài |
| Đánh giá | Hướng đáng thử trước | Không hợp để chuyển prompt, vì trái yêu cầu của chính tài liệu |

`ui/message` là hợp đồng chính thức, không đọc DOM, không dùng cookie. Nhưng có hai điều phải rõ trước khi viết provider:

1. Tài khoản Free của bạn có **Add custom MCP server** hay không. Help Center chỉ nêu Business, Enterprise và Edu.
2. Dùng nó để biến ChatGPT Web thành nguồn model cho chương trình khác có bị coi là “automatically or programmatically extract data or Output” trong [Điều khoản](https://openai.com/policies/terms-of-use/) hay không. Đây là quyết định của bạn, không phải của mã.

Vì vậy bản này không có tool, giao diện hay provider thử nghiệm nào cho hướng đó. Bốn thao tác còn thiếu bằng chứng: gửi lượt, chọn hoặc đọc chế độ, nhận câu trả lời, hủy lượt.

MCP `sampling` không giải quyết được: đặc tả cho server xin client sinh chữ, nhưng tài liệu MCP của ChatGPT đã đọc không nhắc tới nó. `ntl` chưa thấy client nào của ChatGPT nên chưa thể kiểm tra khả năng khai báo.

## Bốn khả năng khác nhau

| Khả năng | Là gì | Trạng thái ở `ntl` |
| --- | --- | --- |
| Đăng nhập bằng ChatGPT | Danh tính | `ntl auth login`, chưa chạy với tài khoản thật |
| Dùng gói qua Responses API | PLAN_AUTH. Không phải phiên web, “does not grant access to their ChatGPT conversations” | Tắt mặc định. Cần `--credits-off`. Chưa gửi lượt nào |
| Custom MCP | ChatGPT gọi `ntl` | Đủ chuỗi với client thử |
| Gửi tin vào phiên web | Mở lượt | Chưa có |

PLAN_AUTH với Free vẫn mâu thuẫn: [Help Center](https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites) ghi công cụ mã nguồn mở “remain available to all ChatGPT users”, còn [cookbook](https://developers.openai.com/cookbook/articles/sign-in-with-chatgpt) và [OpenCode](https://opencode.ai/docs/providers) ghi Plus hoặc Pro. Credit cho ứng dụng tắt mặc định, nhưng `ntl` không đọc được cài đặt đó.

## Ba fork

Đầu nhánh ngày 2026-12-30 không đổi so với [lineage.md](lineage.md): miuuyy `e32d398`, phishbacon `3be4677`, ristiisa `09167a8`. Đã `git fetch` và đếm 0 commit mới ở cả ba. Không chạy mã nào của họ.

Đường suy luận của cả ba là trình duyệt. Dòng dưới đây là ở phishbacon `3be4677`:

| Việc | Nơi | Cách làm |
| --- | --- | --- |
| Nhận lượt từ OpenCode | `src/server.ts` `responseRequest`, `startServer` | HTTP cục bộ giả Responses API, trả SSE |
| Chọn mức suy nghĩ | `src/adapters/chatgpt-web/browser-worker.ts:2204-2415` | Bấm nút trong ô nhập, đọc nhãn hiện ra |
| Theo dõi gửi tin | `browser-worker.ts:435` | Nghe `chatgpt.com/backend-api/f/conversation` |
| Nhận câu trả lời | `browser-worker.ts:2611-2728` | `page.evaluate` trên DOM, chờ nút Stop biến mất |
| Duyệt tool | `browser-worker.ts:673-718` | Tự bấm nút cho phép |
| Hủy | `src/server.ts` `HttpTurnCounter.cancelAll` | `AbortController` của lượt HTTP |
| Giới hạn model | `src/opencode/provider-limits.ts` | Viết lại `opencode.json`, bỏ qua JSONC |

Bốn việc giữa bảng là điều dự án này cấm: đọc DOM, endpoint riêng, tự duyệt. Không có mảnh nào dùng lại được cho nguồn suy luận.

- [#1041](https://github.com/miuuyy/codex-chatgpt-web/issues/1041) còn mở: tài khoản Free lỗi ở mọi lượt trước khi gửi, vì nút suy nghĩ bị nhận nhầm là bộ chọn model. Nút đó chính là nút Think của Free.
- [#1048](https://github.com/miuuyy/codex-chatgpt-web/issues/1048) còn mở: ChatGPT đổi trang làm mất ô nhập.
- [PR 2](https://github.com/ristiisa/opencode-chatgpt-web/pull/2) đã merge: nối provider vào cấu hình OpenCode thật.

Phạm vi đọc lần này: trọn `provider-limits.ts`. 150 trong 261 dòng `doctor.ts`. Khai báo và các dòng khớp tìm kiếm của `server.ts` (1541 dòng), `setup.ts` (748), `browser-worker.ts` (5789). Phần thân còn lại, `launcher/`, các tệp compaction và nội dung test của ba fork chưa đọc. Phần đã đọc từ V3 ở [audit.md](audit.md). Giấy phép: MIT cho cả ba, `LICENSES/` có thêm libnotify LGPL-2.1. Không chép mã.

## Chưa rõ kết quả

`ntl` không gửi lượt nào tới ChatGPT, nên không tạo trạng thái `SENT_UNCONFIRMED` và không tự gửi lại gì. Ở chiều ChatGPT gọi vào, một lệnh ghi mất kết quả trả lại receipt cũ khi gọi lại cùng `request_id`.
