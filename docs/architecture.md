# Kiến trúc

Một binary Rust `ntl` và một plugin TUI mỏng. Không có daemon, cổng mạng hay trình duyệt.

| Tệp | Việc |
| --- | --- |
| `config.rs` | XDG, bản ghi tin cậy theo dự án, allowlist test |
| `policy.rs` | Đường dẫn, tệp nhạy cảm, tệp cấm sửa, phát hiện bí mật |
| `patch.rs` | Unified diff nghiêm ngặt, đọc ghi qua `openat2` |
| `runner.rs` | Test trong bubblewrap |
| `context.rs` | Chọn tệp, dựng gói |
| `session.rs` | Trạng thái, receipt, journal, phục hồi |
| `mcp.rs` | 10 tool MCP qua stdio |
| `guard.rs` | `ntl open`: profile riêng, network namespace, bằng chứng chi phí |
| `modes.rs` | Auto và Think: lựa chọn theo phiên, điều người dùng quan sát |
| `probe.rs` | Repo mồi để thử MCP từ ChatGPT thật |
| `capability.rs`, `install.rs`, `main.rs` | doctor, cài gỡ, CLI và RPC |
| `plugin/ntl-web/` | Lệnh `/ntl…` trong TUI |

## OpenCode → nguồn suy luận → OpenCode

```mermaid
sequenceDiagram
    participant U as Người dùng
    participant O as OpenCode
    participant P as Provider openai của OpenCode
    participant A as api.openai.com
    U->>O: prompt
    O->>P: lượt model
    P->>A: POST /v1/responses, OAuth của người dùng
    A-->>P: stream, tool call
    P-->>O: tool call
    O->>O: quyền và tool native
    O-->>U: kết quả
```

OpenCode mở kết nối và sở hữu lượt. OpenAI xác thực. Quyền của OpenCode quyết định được ghi hay không. `ntl` chỉ khóa các provider khác qua `ntl open --chatgpt`, không nằm trên đường này. Chưa chạy với tài khoản thật. Với phiên chatgpt.com, sơ đồ này không tồn tại: [v3-transport.md](v3-transport.md).

## ChatGPT → MCP → executor

```mermaid
sequenceDiagram
    participant U as Người dùng
    participant C as ChatGPT Web
    participant S as Tunnel OpenAI
    participant T as tunnel-client
    participant N as ntl mcp serve
    U->>C: dán prompt có task_token
    T->>S: long-poll, runtime key
    C->>S: tools/call
    S-->>T: request
    T->>N: JSON-RPC qua stdio
    N->>N: token, quyền, worktree, sandbox
    N-->>T: kết quả
    T->>S: kết quả
    S-->>C: kết quả
```

ChatGPT sở hữu lượt. `tunnel-client` chủ động mở kết nối ra ngoài. `ntl` là executor duy nhất. Câu trả lời cuối ở lại ChatGPT. OpenCode chỉ hiện dữ liệu từ nhật ký cục bộ.

## Trạng thái

`CREATED → CONTEXT_READY → WAITING_USER → RUNNING → TESTING → DONE | FAILED`, cùng `NEEDS_APPROVAL`, `PAUSED`, `BLOCKED`.

- `DONE` chỉ khi mọi test trong allowlist đạt trên đúng diff cuối. Tóm tắt của model không ảnh hưởng.
- `generation` tăng sau mỗi lần ghi hoặc hủy. Phản hồi của lượt cũ bị từ chối.
- Mỗi lần ghi có journal. Sau crash, `resume` so hash rồi hoàn tất, trả về hoặc báo xung đột. Nó không tự ghi lại.
- Một task hoạt động cho mỗi dự án. Khóa bằng `flock`, nhân hệ điều hành tự nhả khi crash.
- Tối đa 3 vòng cho mỗi yêu cầu. Hai bản vá liên tiếp cho cùng một lỗi thì dừng.

## Hỏi tiếp

`ntl follow` mở lại task đã xong trong cùng worktree, tăng `generation` và lưu yêu cầu mới. Gói mới gồm các yêu cầu trước, dòng đã đổi lấy từ `git diff -U0`, kết quả test thật và tệp đã đổi. Tệp không đổi chỉ còn đường dẫn và hash, trừ khi có `--full`. Tóm tắt do quy tắc cố định tạo ra, không gọi model.

Phản hồi có `changes` rỗng là câu trả lời. OpenCode hiện nó cạnh bằng chứng của `ntl`, và task trở lại trạng thái cũ. Đây là lịch sử cục bộ: `ntl` không biết bạn dán vào đoạn chat nào.

## Chế độ

`requested_mode` là điều bạn yêu cầu. `confirmed_mode` là `unknown` ở đầu mỗi lượt và chỉ đổi khi bạn khai bằng `--saw-mode`, với nguồn `user_attested`. Không có giá trị nào mang nghĩa ChatGPT đã xác nhận.

## Plugin ↔ binary

Mỗi lệnh chạy `ntl rpc` một lần. JSON qua stdin gồm `protocol_version`, `request_id`, `session_id`, `workspace_id`, `operation`, `payload`, `deadline`. Tối đa 2 MiB, từ chối trường lạ và phiên bản khác. Kết quả hiện trong hộp thoại, không vào lịch sử phiên, nên model khác không đọc được. Trong `ntl open`, `XDG_*` trỏ vào profile riêng, còn `NTL_XDG_*` giữ vị trí thật cho `ntl rpc`. `server.ts` rỗng vì OpenCode chỉ nạp phần TUI khi phần server cũng nạp.

## Lựa chọn

- JSON ghi nguyên tử, không SQLite: ít bản ghi, một người ghi.
- `rmcp` chỉ bật `server` và `transport-io`. Không có HTTP hay client.
- Bản release dùng `opt-level="s"`, thin LTO, strip. So sánh ở [acceptance.md](acceptance.md).
