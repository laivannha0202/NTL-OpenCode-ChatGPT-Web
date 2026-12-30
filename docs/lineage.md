# Truy vết ba nhánh

miuuyy → phishbacon → ristiisa. Lịch sử đầy đủ, không shallow. Lệnh dùng: `merge-base`, `rev-list --left-right --count`, `log --left-right --cherry-pick --no-merges`, `diff --stat`.

| Cặp | Tổ tiên chung | Riêng bên trái / bên phải |
| --- | --- | --- |
| phishbacon ↔ miuuyy | e32d398, chính là đầu nhánh miuuyy | 33 / 0 |
| ristiisa ↔ miuuyy | 32fd343 (2026-11-09) | 25 / 36 |
| phishbacon ↔ ristiisa | d6db864 (2026-11-09) | 50 / 6 |

phishbacon chứa toàn bộ miuuyy v6.2.2. ristiisa đứng yên từ 2026-11-11 và **thiếu** các bản sửa sau của phishbacon:

- `8fff9f4` receipt không thỏa được chuyển sang compaction thay vì lỗi xác thực.
- `72fd539` từ chối tin quá cỡ ô nhập.
- `3be4677` không thổi phồng quyền tài khoản do dòng gộp trong bộ chọn model.

Ngược lại chỉ ristiisa có `a6cb52f`: cài provider và plugin vào cấu hình OpenCode thật (PR 2). Chính PR đó ghi chưa chạy với OpenCode 2.x và chưa chạy end-to-end.

Phần chuyển từ Codex sang OpenCode của phishbacon: `c9e9263` (khởi đầu `src/opencode/`), `32a7205`, `f5e9723` (receipt và epoch bền qua khởi động lại), `51fa91b`, `5101c0e` (subagent qua giới hạn 2 phút), `2ad746e`, `20541dd` (compaction chia tin).

## Quyết định theo nhóm

M, P, R là miuuyy, phishbacon, ristiisa. “Viết lại” nghĩa là chỉ lấy ý tưởng, không chép mã.

| Nhóm | Tệp và symbol | Khác nhau | Quyết định | Bài kiểm thử giữ lại |
| --- | --- | --- | --- | --- |
| 1. Model, Free, Auto/Think | `chatgpt-web-models.ts`, `model-selection.ts` `selectChatGptModelFamily`, `model-picker.ts` | M = P ở `model-selection.ts`, R cũ hơn. Cả ba còn lỗi #1041 | Bỏ, vì đọc và bấm DOM. ntl chỉ ghi `requested_mode`, `confirmed_mode=unknown` hoặc do người dùng khai | TUI test: không đoán chế độ, không thêm model |
| 2. Phiên và tool result | `opencode/turn-binding.ts` `OpenCodeTurnIssuer/Verifier`, `tool-receipts.ts` `OpenCodeToolReceiptLedger`, `request-auth.ts` | M không có. `turn-binding.ts` P = R, `tool-receipts.ts` khác do 8fff9f4 | Viết lại bằng Rust: token theo task, `generation`, receipt theo ID và hash | Cùng ID khác nội dung, phiên khác, token dự án khác |
| 3. Phản hồi, hủy, lỗi | `browser-worker.ts`, `turn-progress.ts`, `retry-policy.ts`, `adapter-error.ts` | `retry-policy.ts` và `turn-progress.ts` giống nhau ở cả ba | Bỏ streaming và tự gửi lại. Giữ nguyên tắc: không lặp thao tác chưa rõ kết quả | Hủy giữa test, phản hồi muộn, crash giữa hai lần ghi |
| 4. MCP và tunnel | `mcp-server.ts`, `turn-broker.ts`, `tunnel.ts` | P = R ở `turn-broker.ts`, `tunnel.ts`. M có tool `exec` thô | Viết lại với rmcp. Không có shell. Tunnel do người dùng tự chạy | Danh sách tool, `readOnlyHint`, mất kết nối, token hết hạn |
| 5. Context, phục hồi | `compaction-handoff.ts`, `compaction-transaction.ts` | P = R | Bỏ compaction: mỗi gói là trọn ngữ cảnh. Viết lại phục hồi bằng journal và hash | Resume, rollback, xung đột |
| 6. Chế độ | Browser-only, Full harness, Zero Risk | Hai chế độ đầu điều khiển trình duyệt Electron. Zero Risk chép prompt vào clipboard và nhận kết quả qua MCP | Bỏ hai chế độ đầu. WEB_MCP và MANUAL gần với Zero Risk, không dùng tên đó vì vẫn có rủi ro | – |
| 7. Test, CI | M 105, P 119, R 118 tệp trong `tests/`. CI đều có ubuntu-latest | P và R thêm test `opencode-*` | Không chạy CI của họ. Tự viết test tích hợp | `scripts/verify.sh` |

Cài đặt: chỉ R có `host-integration.ts`, nó viết lại `opencode.json` và từ chối JSONC có chú thích. ntl không đụng tệp đó.
