# Kiến trúc

Một binary Rust `ntl` và một plugin TUI mỏng. Không có dịch vụ nền. `ntl open --web` mở một cổng loopback trong không gian mạng riêng của OpenCode, và đóng cùng nó. tunnel-client và cửa sổ trình duyệt chỉ chạy khi bạn dùng tới.

| Tệp | Việc |
| --- | --- |
| `config.rs` | XDG, bản ghi tin cậy theo dự án, allowlist test |
| `policy.rs` | Đường dẫn, tệp nhạy cảm, tệp cấm sửa, phát hiện bí mật |
| `patch.rs` | Unified diff nghiêm ngặt, đọc ghi qua `openat2` |
| `runner.rs` | Test trong bubblewrap |
| `context.rs` | Chọn tệp, dựng gói |
| `session.rs` | Trạng thái, receipt, journal, phục hồi |
| `mcp.rs` | 13 tool MCP qua stdio, thêm 4 tool và một thẻ khi chạy `--web` |
| `browser.rs` | Cửa sổ trình duyệt riêng, điều người dùng xác nhận về tài khoản |
| `tunnel.rs` | Khóa và tiến trình tunnel-client |
| `relay.rs`, `relay.html` | Một phiên OpenCode ↔ một đoạn chat, lượt đang chạy, bằng chứng từng chế độ |
| `resume.rs` | `ntl go`: chọn phiên đã ghép, nhớ phiên vừa dùng, đưa thẻ vắng trở lại |
| `web_host.rs` | Cầu nối Chat Completions trên loopback của OpenCode |
| `windows.rs` | Cửa sổ chat do `ntl` mở, nhìn từ X11: có còn, có bị thu nhỏ, đóng đúng một cái |
| `onboard.rs` | `ntl go` ở repo mới: đề xuất test, hỏi quyền |
| `attach.rs` | Ảnh, PDF, tệp chữ: giải mã trong sandbox, khay theo phiên |
| `index.rs` | Chỉ mục symbol theo blob ID của Git |
| `skills.rs`, `skills/` | Skill có sẵn và skill bạn cài |
| `profile.rs`, `settings.rs` | Hồ sơ tài khoản, lựa chọn của từng hồ sơ |
| `dashboard.rs`, `dashboard/` | Trang quản trị trên 127.0.0.1 |
| `update.rs` | Đặt bản mới cạnh bản cũ, đổi và quay lại |
| `improve.rs` | Số đo cục bộ, bản sao an toàn để tự cải tiến, chấm bản vá |
| `select.rs` | Xếp hạng tệp theo yêu cầu, chọn đoạn của tệp dài |
| `auth.rs` | Đọc danh sách đăng nhập của OpenCode, từ chối điều không nhận ra |
| `guard.rs` | `ntl open`, `ntl auth`: profile riêng, network namespace, nhật ký từng lần mở |
| `evidence.rs` | Một lượt MCP: mã ping, chuỗi bước, hạn, xác nhận của người dùng |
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

OpenCode mở kết nối và sở hữu lượt. OpenAI xác thực. Quyền của OpenCode quyết định được ghi hay không. `ntl` chỉ khóa các provider khác qua `ntl open --chatgpt`, không nằm trên đường này. Chưa chạy với tài khoản thật. Đường qua chatgpt.com của `ntl open --web`: [v5-transport.md](v5-transport.md).

## Lượt của `ntl open --web`

`QUEUED → DELIVERED → SENT → ANSWERED`, cùng `NEEDS_CLICK` và `CANCELLED`.

- Liên kết gắn với phiên OpenCode, workspace và chế độ. Nó chỉ có một lượt đang chạy.
- Thẻ lấy yêu cầu thì yêu cầu biến khỏi tệp. Vì vậy sập, tải lại trang hay mở thẻ thứ hai không gửi lần hai. 
- Mỗi câu trả lời kèm một thẻ ở cuối đoạn chat, vì host tháo thẻ ngoài vùng nhìn. Các thẻ của một đoạn chat trực thay nhau: một thẻ giữ quyền, thẻ khác chỉ nhận sau 20 giây thẻ đó im. Thẻ cầm yêu cầu mà im quá 130 giây thì lượt thành DELIVERY_UNKNOWN, không thẻ nào gửi lại. Lượt ghi lại nó đã giao cho thẻ nào. Ghép đoạn chat mới thì mọi thẻ cũ mất hiệu lực.
- Mỗi hồ sơ có tối đa `parallel` lượt ở ChatGPT. Yêu cầu cũ nhất đi trước.
- Mỗi lượt có token riêng. Câu trả lời được nhận một lần. Gửi lại y hệt thì nhận kết quả cũ, nội dung khác thì bị từ chối.
- Hủy trong OpenCode đóng lượt trước, rồi hủy task: test dừng, token task mất hiệu lực, câu trả lời muộn bị từ chối.
- ChatGPT trả lời xong thì task đóng với nó. Yêu cầu tiếp theo mở lại cùng task với token mới.
- Hết 25 phút thì lượt bị hủy, không tự gửi lại.

`ntl go` chỉ xét liên kết của đúng workspace, chế độ và tài khoản, đã từng có thẻ thật, và phiên còn trong OpenCode ở đúng thư mục. OpenCode tự tạo phiên rỗng cho ID lạ, nên ID không còn thì bị bỏ. Phiên vừa nhận được câu trả lời được ghi vào `go.json`. Nhiều phiên mà chưa có phiên nào được nhớ thì hỏi.

Thẻ vắng được đưa về theo thứ tự: cửa sổ bị thu nhỏ thì hiện lại bên dưới các cửa sổ khác; đoạn chat đã lưu thì mở trong cửa sổ riêng và đóng cửa sổ cũ của nó; chưa lưu thì mở lại các thẻ lần trước; rồi chỉ dẫn, cuối cùng mới là mã mới. Mỗi bước một lần. Yêu cầu nằm ở `QUEUED` suốt thời gian đó và chỉ rời máy một lần.

Tiến độ do Rust ghi hiện trong lượt và ở `/ntl-status`. Câu trả lời về OpenCode một khối, đúng như lúc nó tới. Lời của `ntl` trong đó được đánh dấu **ntl:**.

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

## Một lượt MCP

Mỗi prompt MCP mở một lượt với mã riêng, ghi ở `run.json` cạnh task. Một lần gọi chỉ được tính khi `ping` đúng mã đã tới trước, trên cùng một tiến trình `ntl mcp serve`, và khi thứ tự hợp lý:

1. Đọc tệp. Bản vá phải dựa trên đúng hash đã đọc.
2. Bản vá được duyệt, do bạn hoặc do chính sách.
3. Áp dụng. Kết quả test và diff trước đó mất giá trị.
4. Mọi test trong allowlist đạt trên đúng cây mã sau khi vá.
5. `git_diff` trả về đúng cây mã đó.

Receipt gửi lại không tính lần hai. Hủy, kết nối khác, hết 30 phút, đồng hồ lùi hay đăng xuất đều đóng lượt. `doctor` đọc một tệp nhỏ mỗi task, không đọc nhật ký. `mcp serve --mock` đánh dấu client thử, và nhãn đó không gỡ được bằng xác nhận tay.

`ntl` thấy kết quả đã giao cho transport. ChatGPT hay OpenCode đã nhận hay chưa luôn ghi `UNKNOWN`.

## Chọn tệp

Cho gói dán tay: không cache, không model. Thứ tự: dòng lỗi, tệp được nêu tên, nơi định nghĩa hàm được nêu, test cùng tên, import, nơi dùng, manifest, README. Tối đa 16 tệp và 96 KiB. Tệp dài hơn 32 KiB chỉ gửi 40 dòng quanh chỗ liên quan, kèm hash của cả tệp. Tệp bạn nêu bằng `--file` luôn gửi đủ.

Khi ChatGPT tự gọi tool, `find_symbol` dùng chỉ mục theo blob ID: đổi tên, xóa, đổi nhánh hay worktree khác đều đúng mà không cần quy tắc riêng, và chỉ blob mới phải phân tích.

## Trạng thái

`CREATED → CONTEXT_READY → WAITING_USER → RUNNING → TESTING → DONE | FAILED`, cùng `NEEDS_APPROVAL`, `PAUSED`, `BLOCKED`.

- `DONE` chỉ khi mọi test trong allowlist đạt trên đúng diff cuối. Tóm tắt của model không ảnh hưởng.
- `generation` tăng sau mỗi lần ghi hoặc hủy. Phản hồi của lượt cũ bị từ chối.
- Mỗi lần ghi có journal. Sau crash, `resume` so hash rồi hoàn tất, trả về hoặc báo xung đột. Nó không tự ghi lại.
- Một task hoạt động cho mỗi phiên và chế độ. Auto và Think của một phiên là hai đoạn chat, hai task, hai worktree. Tệp trong khay nhớ chế độ lúc được chọn và không tự sang chế độ kia.
- Thẻ chỉ được coi là đang mở để gửi hộ khi trang của nó được nạp trong lần chạy hiện tại của trình duyệt. Câu hỏi cuối của thẻ đã đóng có thể tới muộn qua tunnel.
- Trước khi `take` ghi vào cây chính đã đổi, test chạy lại trên bản sao của cây đó cộng bản vá.
- Khóa bằng `flock`, nhân hệ điều hành tự nhả khi crash.
- Tối đa 3 vòng cho mỗi yêu cầu. Hai bản vá liên tiếp cho cùng một lỗi, hoặc bản vá đưa mã về trạng thái đã đỏ, thì dừng.
- `take` ghi vào cây chính khi mọi test đạt trên đúng diff đó, bạn nêu đúng hash của diff, và mọi tệp ở cây chính còn như lúc task bắt đầu. Sai một tệp thì không ghi tệp nào.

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
