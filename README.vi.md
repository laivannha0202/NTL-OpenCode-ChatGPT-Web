# ntl

Công cụ cục bộ nhận bản vá từ ChatGPT Web, kiểm tra, áp dụng trong worktree riêng và chạy test trong sandbox. Dùng được ngay trong OpenCode 2.x qua các lệnh `/ntl…`.

## Đọc trước: chưa đạt FULL

**Chưa có “GPT Web Free Auto” hay “GPT Web Free Think” trong `/models`.** Tôi không tìm thấy API chính thức nào để ứng dụng ngoài gửi lượt vào phiên chatgpt.com. Các fork hiện có làm được vì chúng điều khiển trình duyệt, cách bạn đã cấm và điều khoản OpenAI cũng cấm trích xuất đầu ra tự động. Hiển thị hai model đó sẽ là giả.

| Chế độ | Trạng thái | Thao tác mỗi vòng |
| --- | --- | --- |
| MANUAL | Chạy được, đã thử trong TUI OpenCode 2.6.7 với phản hồi mẫu | Dán gói, bấm Copy, gõ `/ntl-apply` |
| WEB_MCP | Server và quyền đã thử bằng MCP client riêng. Chưa thử với ChatGPT | Dán prompt một lần, cộng các lần duyệt |
| Đăng nhập ChatGPT chính thức | Chưa thử với tài khoản Free | Không, nếu tài khoản được phép |

Chưa có lượt ChatGPT thật nào được chạy khi xây dự án này. Bằng chứng: [docs/audit.md](docs/audit.md).

## Nên thử trước: đăng nhập chính thức

OpenAI cho công cụ mã nguồn mở, có OpenCode, dùng gói ChatGPT. Nếu tài khoản Free của bạn được phép, bạn chỉ cần dán prompt một lần trong OpenCode.

```sh
ntl open --chatgpt      # chỉ provider openai được phép, OPENAI_API_KEY bị gỡ khỏi môi trường
```

Trong OpenCode: `/connect` → OpenAI → **Sign in with ChatGPT** → `/models`.

- Nguồn mâu thuẫn: Help Center ghi mọi người dùng ChatGPT đều được, tài liệu OpenCode ghi cần Plus/Pro, hai người dùng Free báo lỗi `Request failed: 400`.
- Đây là hạn mức gói qua Responses API, không phải phiên chat web và không có Auto/Think của giao diện web.
- Trước khi dùng, mở ChatGPT → Settings → Usage và để tắt mục cho ứng dụng dùng credit.
- Không chọn nhập API key. Khóa API lưu sẵn trong OpenCode vẫn tính tiền và `ntl` không phát hiện được.
- Mục **Codex browser** được báo là chạy với Free, nhưng gọi endpoint riêng của chatgpt.com. Nó nằm ngoài phạm vi bạn cho phép, nên không hướng dẫn ở đây.

## Cài

Cần Rust 1.89+, git, bubblewrap, xclip. Máy đã khảo sát thiếu Rust. Một toolchain riêng nằm ở `~/.cache/ntl-toolchain`:

```sh
export RUSTUP_HOME=~/.cache/ntl-toolchain/rustup CARGO_HOME=~/.cache/ntl-toolchain/cargo
export PATH=$CARGO_HOME/bin:$PATH
cargo build --release --locked
scripts/demo.sh                      # thử trên repo tạm
target/release/ntl install --dry-run
target/release/ntl install           # ~/.local/bin/ntl và ~/.config/opencode/plugins/ntl-web/
ntl doctor
```

`install` không mở hay sửa `opencode.json(c)`.

## Dùng hằng ngày (MANUAL)

```sh
cd dự-án
ntl init --test 'unit=python3 -m unittest discover -s tests'   # một lần cho mỗi dự án
ntl open
```

Trong OpenCode:

1. `/ntl Sửa lỗi hàm cộng trong calc.py`. Lần đầu, ntl liệt kê tệp sẽ chia sẻ. Thêm `--yes` để đồng ý.
2. Mở chatgpt.com, tự chọn Think hoặc để thường, dán và gửi.
3. Bấm Copy ở khối JSON, quay lại gõ `/ntl-apply`.
4. Test còn đỏ thì gói tiếp theo đã nằm trong clipboard. Lặp từ bước 2, tối đa 3 vòng.
5. `/ntl-report` hiện bằng chứng, diff và lệnh `git apply` để đưa vào repo gốc.

| Lệnh | Việc |
| --- | --- |
| `/ntl [--think\|--auto] [--file tệp] [--yes] yêu cầu` | Tạo task và gói |
| `/ntl-mcp …` | Tạo task cho WEB_MCP |
| `/ntl-apply` | Vá theo clipboard, chạy test |
| `/ntl-approve hash` | Duyệt bản vá từ MCP |
| `/ntl-status`, `/ntl-report`, `/ntl-cancel` | Trạng thái, bằng chứng, hủy |
| `/ntl-resume [rollback]` | Tiếp tục, hoặc bỏ lần ghi dở |

Mỗi lệnh có bản CLI tương ứng, thêm `--json` cho máy đọc. Xem `ntl --help`.

`ntl open` khóa mọi provider để một prompt gõ nhầm không đi tới OpenCode Zen. Nó cũng tắt cấu hình OpenCode nằm trong dự án cho phiên đó. Nếu bạn mở `opencode` thường, prompt không bắt đầu bằng `/ntl` vẫn đi tới model bạn đang chọn.

Test cần toolchain ngoài `/usr`: `ntl init --ro-bind /đường/dẫn/toolchain`. Sandbox không có mạng, nên dependency phải có sẵn.

## WEB_MCP

Cần hai quyền mà chỉ bạn kiểm tra được:

1. Mở <https://chatgpt.com/plugins>, bấm **+**. Có **Add custom MCP server** thì tiếp tục.
2. Tạo tunnel tại <https://platform.openai.com/settings/organization/tunnels> và runtime key giới hạn Tunnels **Read + Use**. Nếu trang đòi thanh toán, dừng lại. Không dùng admin key.

Các lệnh dưới lấy từ tài liệu tunnel-client, tôi chưa chạy:

```sh
tunnel-client init --sample sample_mcp_stdio_local --profile ntl --tunnel-id tunnel_… \
  --mcp-command "$HOME/.local/bin/ntl --root /đường/dẫn/dự-án mcp serve"
read -rs CONTROL_PLANE_API_KEY && export CONTROL_PLANE_API_KEY
tunnel-client run --profile ntl
```

Tạo plugin tên `ntl` với Connection = Tunnel. Chạy `ntl doctor --live` để lấy nonce, nhờ ChatGPT gọi `ping` với nonce đó, rồi chạy lại. Khi mục D là PASS, dùng `/ntl-mcp yêu cầu`.

Mặc định mỗi bản vá cần `/ntl-approve hash`. `ntl init --write auto` bỏ bước đó, chỉ trong worktree. Xác nhận của ChatGPT vẫn do bạn bấm.

## Khôi phục và gỡ

```sh
ntl cancel
ntl resume            # hoặc: ntl resume --rollback
ntl clean             # xóa worktree của task đã xong
ntl uninstall --dry-run
ntl uninstall         # giữ tệp bạn đã sửa. --purge xóa cả trạng thái và worktree
```

Nhật ký không chứa mã nguồn: `~/.local/state/ntl/tasks/<task>/events.jsonl`. Gói và diff nằm cùng thư mục, quyền 0600.

## Kiểm tra

`scripts/verify.sh` chạy mọi kiểm tra không cần tài khoản. Xem [docs/acceptance.md](docs/acceptance.md), [docs/architecture.md](docs/architecture.md), [docs/security.md](docs/security.md), [docs/lineage.md](docs/lineage.md).
