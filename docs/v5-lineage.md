# Truy vết V5: ý tưởng nào lấy từ fork, phần nào làm khác

Kiểm lại ngày 2026-12-30 bằng `git ls-remote`: cả ba fork không có commit mới so với [lineage.md](lineage.md). Không chạy installer hay mã nào của họ. Không chép mã. Cả ba là MIT.

| Fork | SHA |
| --- | --- |
| miuuyy/codex-chatgpt-web | `e32d3989bc26e84bc65d4397a318609acb21dfb2` |
| phishbacon/opencode-chatgpt-web | `3be4677d3cc7eece8dbf619783c93b011ce40441` |
| ristiisa/opencode-chatgpt-web | `09167a8e96dc23f8841934abe6130ad2839b000d` |

Đường dẫn dưới đây là ở phishbacon `3be4677`, bản chứa trọn miuuyy.

| Phần | Ở fork | Ở V5 | Trạng thái |
| --- | --- | --- | --- |
| Cửa sổ và profile | `launcher/electron/browser-host.cjs`, partition `persist:codex-web-gpt-chatgpt` trong Electron | `src/browser.rs`: trình duyệt có sẵn của máy, `--user-data-dir` riêng, không cổng điều khiển | Đã mở thật, người dùng đã đăng nhập |
| Gửi lượt | `src/adapters/chatgpt-web/browser-worker.ts`: điền ô nhập, bấm nút, nghe `backend-api/f/conversation` | Thẻ MCP App gửi `ui/message` (`src/relay.html`) | Fixture. Chưa thử với ChatGPT |
| Nhận câu trả lời | `browser-worker.ts`: `page.evaluate` đọc DOM | ChatGPT gọi tool `submit_reply` (`src/relay.rs`) | Fixture. Chưa thử với ChatGPT |
| Chọn Auto, Think | `browser-worker.ts:2204-2415`, bấm và đọc nhãn | Người dùng tự chọn và tự xác nhận | Không tự động |
| Cầu nối OpenCode | `src/server.ts` `responseRequest`, giả Responses API | `src/web_host.rs`, Chat Completions trên loopback riêng của OpenCode | Chạy với OpenCode 2.6.7 |
| Danh mục model | `src/model-catalog.ts`, `src/opencode/provider-limits.ts` viết lại `opencode.json` | Cấu hình truyền qua biến môi trường của riêng tiến trình đó. Model chỉ hiện sau lượt thật | Chạy với OpenCode 2.6.7 |
| Broker và receipt | `turn-broker.ts` `TurnBroker`, `opencode/tool-receipts.ts` `OpenCodeToolReceiptLedger` | Giữ nguyên tắc V3: receipt theo ID và hash, trong `src/session.rs`. Lượt chat có token riêng trong `src/relay.rs` | Có test |
| Gắn phiên | `opencode/turn-binding.ts` `OpenCodeTurnIssuer`, `OpenCodeTurnVerifier` | Header `x-opencode-session` cộng workspace và chế độ thành một liên kết | Có test |
| MCP cho website | `opencode/website-connector.ts` `resolveWebsiteMcpContract` | `ntl mcp serve --web`, một server cho mọi dự án đang mở | Qua tunnel-client thật, control plane giả |
| Tunnel | `src/tunnel.ts` `installTunnelClient`, `installRuntimeKey`, `connectTunnel` | `src/tunnel.rs`. Không tự tải, kiểm checksum, khóa nhập ẩn | Như trên |
| Setup, doctor | `src/setup.ts` `setup`, `src/doctor.ts` `runDoctor` | `ntl setup` chạy lại được, `ntl doctor` | Có test |
| Hủy | `src/server.ts` `HttpTurnCounter.cancelAll` | Đóng kết nối của OpenCode làm mất hiệu lực lượt, token và test đang chạy | Có test |
| Compaction | `compaction-handoff.ts`, `compaction-transaction.ts` | Không có. OpenCode không tự nén, `/compact` bị từ chối tại chỗ | Có test |

## Ba chế độ của fork

| Chế độ | Tự gửi | Tool local | Nhận xét |
| --- | --- | --- | --- |
| Browser-only | Có, bằng cách điều khiển trang | Không | README dòng 118 ghi rõ không có tool |
| Full harness | Có, bằng cách điều khiển trang | Có, qua MCP | Vẫn đọc DOM để lấy câu trả lời |
| Zero Risk | Không, người dùng dán | Có, qua connector riêng | Không đọc trang. Gần với V5 nhất |

V5 khác Zero Risk ở chỗ người dùng chỉ dán một lần cho mỗi phiên. Các yêu cầu sau do thẻ gửi bằng `ui/message`. V5 không dùng tên Zero Risk vì vẫn có rủi ro, xem [v5-transport.md](v5-transport.md).
