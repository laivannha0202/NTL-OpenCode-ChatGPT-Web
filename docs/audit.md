# Khảo sát và bằng chứng

Ngày 2026-12-30. Máy đo cũng là máy đích: i9-8950HK, 62 GiB RAM khả dụng cho hệ điều hành, CaramOS 1.7.0.4 Xfce X11, kernel 7.0.0-56. OpenCode 2.6.7, bubblewrap 0.9.0, git 2.43.0. Lúc đầu thiếu rustc, cargo, node, bun, tunnel-client, jq.

## Nhận định

| Nhận định | Nguồn | Đã chạy? | Tin cậy | Hạn chế |
| --- | --- | --- | --- | --- |
| Không có API công khai để ứng dụng ngoài gửi lượt vào phiên chatgpt.com | Tìm trong tài liệu OpenAI, không thấy | Không | Trung bình | Không tìm thấy không chứng minh là không có |
| Sign in with ChatGPT cho công cụ mã nguồn mở gọi `api.openai.com/v1/responses` bằng gói ChatGPT | [Tài liệu OpenAI](https://developers.openai.com/siwc/token-sharing-open-source) | Không | Cao về sự tồn tại | Đang preview |
| OpenCode 2.6.7 cài sẵn luồng đó | `packages/core/src/plugin/provider/chatgpt.ts`, tag v2.6.7. [OpenAI liệt kê OpenCode](https://learn.chatgpt.com/docs/sign-in-with-chatgpt) | Không | Cao | Cần đăng nhập |
| Tài khoản Free dùng được luồng đó | Có: [Help Center](https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites) “open-source tools remain available to all ChatGPT users”. Không: [OpenCode #70594](https://github.com/anomalyco/opencode/issues/70594), tài liệu OpenCode, cookbook OpenAI | Không | UNKNOWN | Lỗi 400 là báo cáo của người dùng, chưa tái hiện |
| Đăng nhập Codex cũ gọi `chatgpt.com/backend-api/codex` | `provider/openai.ts:32` | Không | Cao | Endpoint riêng, loại khỏi phạm vi |
| Free thêm được custom MCP server | Không: [Help Center](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt) chỉ nêu Business, Enterprise, Edu. Có: [nhân viên OpenAI](https://community.openai.com/t/developer-mode-missing-from-security-login-on-chatgpt-pro/1402157) “all eligible users”, một người dùng Free báo thấy nút | Không | UNKNOWN | Diễn đàn không phải cam kết |
| Không cần bật Developer Mode | Help Center và nhân viên OpenAI | Không | Cao | Một người dùng Free nói vẫn cần |
| Tunnel cần Read + Use để chạy, Read + Manage để tạo. Mỗi request tối đa 120 giây | [Tài liệu tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) | Không | Cao | Không thấy thông tin phí: UNKNOWN |
| MCP Events cho server gửi sự kiện vào chat đã đăng ký | [Tài liệu](https://developers.openai.com/plugins/build/mcp-events) | Không | Cao | Cần HTTP và webhook, không trả câu trả lời về OpenCode, nên không thay được provider |
| Điều khoản cấm “automatically or programmatically extract data or Output” | [Terms of Use](https://openai.com/policies/terms-of-use/) | Không áp dụng | Cao | Không phải tư vấn pháp lý |
| Free có Think trên web | [Free FAQ](https://help.openai.com/en/articles/9275245-chatgpt-free-tier-faq) | Không | Cao | Đổi theo thời gian |
| Plugin TUI OpenCode chạy lệnh mà không gọi model | `scripts/opencode_test.py` | Có | Cao | Bản 2.6.7 |
| `session.synthetic({resume:false})` không hiện trong lịch sử | Thử trên server thật, tin nằm trong inbox | Có | Cao | Vì vậy plugin dùng hộp thoại TUI |
| Cấu hình nạp trước thắng về policy, kể cả config user | `config.ts`, `managed-policy.ts` và thử thật | Có | Cao | Vì vậy `ntl open` dùng profile riêng |
| Bỏ `OPENAI_API_KEY` khỏi môi trường không chặn được khóa đã lưu trong OpenCode | `credential.ts`, và bẫy localhost nhận 6 yêu cầu ở bản 0.1.0 | Có | Cao | Đã sửa |
| `opencode auth list --format json` cho biết loại `key` hay `oauth` mà không in khóa | `connection.ts`, thử với khóa giả | Có | Cao | Bản 2.6.7 |
| `--standalone` dùng server riêng, `--server` nối tới server khác | `standalone.ts`, `--help` | Có | Cao | `ntl open` từ chối `--server` |
| tunnel-client 0.0.23 chạy được `ntl` qua stdio, kể cả đường dẫn có dấu cách | `scripts/tunnel_test.py` | Có, với control plane giả | Cao | Chưa qua tunnel thật |
| OpenCode mới mở sẵn một model Zen miễn phí | Màn hình TUI profile rỗng | Có | Cao | Lý do có `ntl open` |

## Báo lỗi ở upstream, chưa tái hiện

- [#1041](https://github.com/miuuyy/codex-chatgpt-web/issues/1041): Free bị nhận nhầm là có bộ chọn model. Mã gây lỗi vẫn còn ở cả ba nhánh.
- [#1048](https://github.com/miuuyy/codex-chatgpt-web/issues/1048): mất ô nhập sau khi ChatGPT đổi form. Selector cũ vẫn còn ở cả ba nhánh.
- [Discussion 188](https://github.com/miuuyy/codex-chatgpt-web/discussions/188): chính tác giả lo cách làm này bị coi là lạm dụng.

## Repo tham khảo

Bản clone nằm ở `~/.cache/ntl-reference`, tải ngày 2026-12-30, không chạy mã nào trong đó.

| Repo | SHA | Tệp | License |
| --- | --- | --- | --- |
| miuuyy/codex-chatgpt-web | e32d3989bc26e84bc65d4397a318609acb21dfb2 (v6.2.2) | 357 | MIT |
| phishbacon/opencode-chatgpt-web | 3be4677d3cc7eece8dbf619783c93b011ce40441 | 391 | MIT |
| ristiisa/opencode-chatgpt-web | 09167a8e96dc23f8841934abe6130ad2839b000d (v6.1.18-rc3.oc.2) | 391 | MIT |
| openai/tunnel-client | 3d5bdb319bbb148c3fb0490b9a716c171ad14377 | 746 | Apache-2.0 |
| anomalyco/opencode | đọc tag v2.6.7: e78283a2217c8c7501c5b45a4687ab1781f8e8c2 | 18379 ở nhánh dev | MIT |
| modelcontextprotocol/rust-sdk | 3a97846e4ba8dca27885c67f5f8a87767feb4e4f, dùng crate rmcp 3.17.1 | 348 | chuyển từ MIT sang Apache-2.0 |

### Phạm vi đã đọc: đây không phải audit toàn bộ

Đã so toàn bộ danh mục tệp (`diff -rq`) và lịch sử Git của ba fork. Nội dung đã đọc:

- Trọn vẹn ở ristiisa: `docs/architecture.md`, `docs/security-model.md`, `src/opencode/{provider-catalog,request-auth,identity-plugin-entry,website-connector}.ts`, `src/adapters/chatgpt-web/retry-policy.ts`. Ở miuuyy: `src/adapters/chatgpt-web/model-selection.ts`.
- Một phần: `model-picker.ts`, `composer.ts`, `mcp-server.ts`, `tool-receipts.ts`, `turn-binding.ts`, `host-integration.ts`, `browser-worker.ts`, `package.json`, `ci.yml`. Với các tệp này chỉ xem khai báo hoặc vài đoạn.
- Đọc thêm cho V3, trọn vẹn: `tool-receipts.ts` và `transport-budget.ts` ở phishbacon, `provider-limits.ts` ở phishbacon, `identity-settings.ts` ở ristiisa. Một phần: `host-integration.ts` (420 trong 490 dòng), `turn-broker.ts` (khoảng 350 trong 1809 dòng), `compaction-handoff.ts` (300 trong 558 dòng).
- Chỉ xem tên hàm: `server.ts`, `setup.ts`, `doctor.ts`, `tunnel.ts`, các tệp compaction khác. Chỉ xem tiêu đề: `TROUBLESHOOTING.md`, `security-model.md` ở V3.
- OpenCode 2.6.7: định nghĩa kiểu của plugin, `config.ts`, `config/plugin/policy.ts`, `managed-policy.ts`, `standalone.ts`, phần đầu của `credential.ts`, `server-process.ts`, `config/discovery.ts`, `provider/chatgpt.ts`, `provider/opencode.ts`.
- tunnel-client: `docs/protocol.md` phần poll và response, `docs/onboarding.md`, một phần `permissions.md`, `configuration.md`, `stdio_command.go`.

Chưa đọc nội dung: phần lớn `browser-worker.ts`, thân của `server.ts`, `setup.ts`, `doctor.ts`, `dev-host.ts`, gần hết `launcher/`, nội dung test của ba fork, các tệp trong `LICENSES/`, và phần còn lại của OpenCode, tunnel-client, rust-sdk. Lý do: đường chạy của ba fork dựa vào điều khiển trình duyệt nên bị loại, và dự án không chép mã từ đó. Thread Reddit bị chặn bot nên cũng chưa đọc.
