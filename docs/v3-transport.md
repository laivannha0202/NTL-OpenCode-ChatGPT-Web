# Đường suy luận: đã kiểm tra những gì

Đọc ngày 2026-12-30. OpenCode 2.6.7 (tag `e78283a2`), tunnel-client 0.0.23, rmcp 3.17.1.

**Kết luận: `OPENCODE_INITIATED_UNAVAILABLE` cho cả Auto và Think.** Thiếu cả bốn thao tác: gửi lượt vào phiên web, chọn hoặc đọc chế độ, nhận phản hồi, hủy lượt.

## Bốn đường

| | Phiên chatgpt.com | ChatGPT gọi MCP | Sign in with ChatGPT | Dán tay |
| --- | --- | --- | --- | --- |
| Ai mở lượt | Người dùng, trên web | Người dùng, trên web | OpenCode | Người dùng, trên web |
| Ai suy luận | ChatGPT Web | ChatGPT Web | Responses API | ChatGPT Web |
| Công cụ | Của ChatGPT | 10 tool của `ntl` | Tool native của OpenCode | Không |
| Câu trả lời về OpenCode | Không có giao diện | Không. Chỉ có nhật ký tool | Có, stream | Qua clipboard |
| Chọn Auto hoặc Think | Người dùng bấm | Người dùng bấm | Không có hai chế độ này | Người dùng bấm |
| Quyền | Tài khoản | Custom MCP, Tunnels Read + Use | Gói đủ điều kiện | Không cần thêm |
| Phí | Theo gói | UNKNOWN cho tunnel | Hạn mức gói, có thể dùng credit nếu bạn bật | Theo gói |
| Trạng thái | BLOCKED | Chưa thử với ChatGPT thật | AUTH_PLAN_UNSUPPORTED với Free, chưa thử | Đã thử với phản hồi mẫu |

## Bằng chứng

- [Sign in with ChatGPT cho mã nguồn mở](https://developers.openai.com/siwc/token-sharing-open-source): quyền này dành cho “eligible Responses API requests” và “does not grant access to their ChatGPT conversations or other account context”.
- [Help Center](https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites): ứng dụng dùng gói không được truy cập hội thoại. Trang này ghi công cụ mã nguồn mở dùng được với mọi người dùng ChatGPT.
- [OpenCode](https://opencode.ai/docs/providers): ghi cần ChatGPT Plus hoặc Pro. [Issue 70594](https://github.com/anomalyco/opencode/issues/70594) báo tài khoản Free gặp lỗi 400. Hai nguồn này mâu thuẫn với Help Center, nên Free được coi là chưa hỗ trợ.
- [Secure MCP Tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels): sản phẩm OpenAI gửi yêu cầu, tunnel-client lấy về. Không có chiều ngược lại để mở một lượt chat.
- [Custom MCP](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt): nêu Business, Enterprise và Edu.
- [Terms of Use](https://openai.com/policies/terms-of-use/): cấm trích xuất đầu ra tự động. Vì vậy không có adapter đọc trang web.
- Phía OpenCode không thiếu gì: `Plugin.setup(context)` có `provider.transform` và `aisdk.hook`, đủ để đăng ký provider. Thứ thiếu là nguồn suy luận hợp lệ.

Không tìm thấy một giao diện không chứng minh nó không tồn tại. Nếu OpenAI công bố, điểm thêm vào là `plugin/ntl-web/server.ts`.

## Chưa rõ kết quả

`ntl` không gửi lượt nào tới ChatGPT, nên không có trạng thái `SENT_UNCONFIRMED` ở chiều đó và không có gì để tự gửi lại. Ở chiều ChatGPT gọi vào, một lệnh ghi mất kết quả được trả lại bằng receipt cũ khi gọi lại cùng `request_id`. `scripts/tunnel_test.py` thử đúng tình huống này.

Không có adapter Rust cho đường suy luận trong mã. Viết nó khi chưa có hợp đồng nghĩa là đoán giao diện.
