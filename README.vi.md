# NTL-OpenCode-ChatGPT-Web

`ntl` nhận bản vá do ChatGPT Web viết, kiểm tra, áp dụng trong một Git worktree riêng và chạy test trong sandbox. Bạn điều khiển nó trong OpenCode 2.x bằng các lệnh `/ntl…`, hoặc bằng dòng lệnh. Tác giả: Lại Văn Nhã. [English](README.md)

## Đọc trước: chưa có “GPT Web Free Auto” và “Think” trong `/models`

Bạn chưa thể chọn model ChatGPT Web Free trong OpenCode, gõ yêu cầu một lần rồi nhận câu trả lời. Chưa có đường chính thức nào đã được kiểm chứng cho việc đó. Tài liệu OpenAI có một hướng đáng thử, nhưng nó cần tài khoản có nút **Add custom MCP server** và không chọn được Auto hay Think. Sign in with ChatGPT là dịch vụ khác: nó dành cho Responses API. Các fork có hai model như vậy đều điều khiển trình duyệt, cách dự án này không dùng. Bằng chứng: [docs/v4-transport.md](docs/v4-transport.md).

| | Auto | Think |
| --- | --- | --- |
| Có trong `/models` | Không | Không |
| MANUAL: dán gói, chép câu trả lời | Chạy trong TUI OpenCode, thử với phản hồi mẫu | Chạy trong TUI OpenCode, thử với phản hồi mẫu |
| WEB_MCP: ChatGPT gọi `ntl` qua tunnel | Thử với `tunnel-client` thật và control plane giả | Như Auto |
| Đã thử bằng tài khoản ChatGPT Free thật | Chưa | Chưa |
| ChatGPT xác nhận chế độ | Không bao giờ. `ntl` chỉ ghi điều bạn yêu cầu và điều bạn nói đã thấy | Như Auto |
| Streaming | Không | Không |

Đã thử trên CaramOS 1.7 (nền Ubuntu 24.04, x86_64), OpenCode 2.6.7, bubblewrap 0.9.0. Trạng thái từng mục: [docs/v4-matrix.md](docs/v4-matrix.md).

## Cài

Cần Rust 1.89+, git, bubblewrap. xclip cần cho các bước clipboard. Trên máy đã khảo sát, toolchain nằm ở `~/.cache/ntl-toolchain`:

```sh
export RUSTUP_HOME=~/.cache/ntl-toolchain/rustup CARGO_HOME=~/.cache/ntl-toolchain/cargo
export PATH=$CARGO_HOME/bin:$PATH
cargo build --release --locked
scripts/demo.sh                      # repo tạm, phản hồi cố định, không AI, không đụng gì của bạn
target/release/ntl install --dry-run
target/release/ntl install           # ~/.local/bin/ntl và plugin cho OpenCode thường
ntl doctor
```

`install` không mở hay sửa `opencode.json(c)`. `ntl open` tự mang plugin theo, nên không cần `install` cho riêng nó.

Có gói dựng sẵn từ `scripts/package-linux.sh` thì giải nén rồi chạy `./ntl install`. Bản này cần glibc ghi trong `BUILD.json`. Chưa có bản nào được phát hành trên GitHub.

## Dùng hằng ngày

```sh
cd dự-án
ntl init --test 'unit=python3 -m unittest discover -s tests'   # một lần cho mỗi dự án
ntl open
```

Trong OpenCode:

1. `/ntl --think Sửa lỗi hàm cộng trong calc.py`. Nêu tên tệp, tên hàm, hoặc dán nguyên lỗi biên dịch. Lần đầu, ntl liệt kê tệp sẽ chia sẻ và lý do. Thêm `--yes` để đồng ý.
2. Mở chatgpt.com, tự chọn Think, dán và gửi.
3. Bấm Copy ở khối JSON, quay lại gõ `/ntl-apply`.
4. Test còn đỏ thì gói tiếp theo đã nằm trong clipboard. Tối đa 3 vòng.
5. ChatGPT nói thiếu mã? `/ntl-more src/a.rs:100-200`, rồi dán lại vào cùng đoạn chat.
6. `/ntl-follow Bạn vừa thay dòng nào?` để hỏi tiếp. `/ntl-report` hiện diff, kết quả test thật và lệnh `git apply` cho repo gốc.

Mỗi vòng bạn làm bốn thao tác: dán, gửi, Copy, `/ntl-apply`.

| Lệnh | Việc |
| --- | --- |
| `/ntl [--think\|--auto] [--file tệp] [--yes] yêu cầu` | Tạo task và gói |
| `/ntl-mcp …` | Tạo task để ChatGPT tự làm qua MCP |
| `/ntl-apply` | Vá theo clipboard, chạy test |
| `/ntl-more tệp[:đầu-cuối]` | Gửi thêm tệp hoặc dòng cho gói đang chờ |
| `/ntl-follow [--full] câu hỏi` | Tiếp tục task đã xong. `--full` gửi lại đủ tệp cho đoạn chat mới |
| `/ntl-modes [auto\|think]` | Trạng thái từng chiều, vì sao bị chặn, chọn cho phiên này |
| `/ntl-approve hash` | Duyệt bản vá từ MCP |
| `/ntl-status` | Trạng thái. Với task MCP, tự cập nhật từng bước |
| `/ntl-report`, `/ntl-doctor` | Bằng chứng, kiểm tra |
| `/ntl-cancel`, `/ntl-resume [rollback]` | Hủy, tiếp tục, hoặc bỏ lần ghi dở |

Mỗi lệnh có bản CLI tương ứng, thêm `--json` cho máy đọc. Xem `ntl --help`.

Gói thứ hai trở đi không gửi lại tệp không đổi, nên hãy dán vào **cùng đoạn chat**. Nếu đã mở đoạn chat mới: `/ntl-cancel` rồi `/ntl-resume`.

Test cần toolchain ngoài `/usr`: `ntl init --ro-bind /đường/dẫn/toolchain`. Sandbox không có mạng, nên dependency phải có sẵn.

## Chi phí

- `ntl` không gọi API suy luận.
- `ntl open` mở OpenCode trong profile riêng. Mọi provider bị chặn, và cả nhóm tiến trình nằm trong không gian mạng chỉ có loopback. Không dựng được lớp cách ly này thì nó thoát với `COST_GUARD_UNVERIFIED` trước khi OpenCode nhận bất cứ gì. Cấu hình, đăng nhập và lịch sử OpenCode của bạn không bị dùng hay sửa, nên giao diện và lịch sử cũ cũng không hiện ở đó.
- Lớp bảo vệ chỉ áp dụng cho những gì `ntl open` mở. Chạy `opencode` thường thì prompt thường vẫn đi tới model bạn đang chọn.
- `ntl open --chatgpt` là đường riêng, có mạng, và không bao giờ tự bật khi ChatGPT Web lỗi. Nó dùng Responses API theo gói của bạn. OpenCode ghi cần Plus hoặc Pro, một người dùng Free báo lỗi 400. Đăng nhập bằng `ntl auth login`. Rồi vào ChatGPT → Settings → Usage, tắt mục cho ứng dụng dùng credit, và mở bằng `ntl open --chatgpt --credits-off`. Cờ này chỉ ghi lời của bạn, vì `ntl` không đọc được cài đặt đó.
- `ntl` không đo yêu cầu mạng và không xem được hóa đơn. `ntl cost` in lần mở gần nhất, cách ly đã dựng, và lý do nếu bị từ chối. Phí thật luôn là `UNKNOWN`.

### Khi `ntl open --chatgpt` báo profile có API key

```sh
ntl auth status                                   # loại đăng nhập và mã, không in khóa hay email
ntl auth logout --profile chatgpt --dry-run
ntl auth logout --profile chatgpt --credential cred_…
```

Lệnh này chỉ đụng profile riêng của `ntl`. Đăng nhập của OpenCode thường còn nguyên.

## WEB_MCP

Cần tài khoản có nút **Add custom MCP server** và một tunnel của OpenAI. Help Center chỉ nêu Business, Enterprise và Edu, nên Free có thể không có. Cách cài, kiểm tra, thu hồi và gỡ: [docs/tunnel.vi.md](docs/tunnel.vi.md). `ntl probe start` tạo repo mồi để bạn thử mà không đụng dự án thật.

Bạn dán prompt một lần. Sau đó `/ntl-status` hiện từng bước ChatGPT làm. Tiến độ đó do `ntl` ghi, còn câu trả lời của ChatGPT nằm ở ChatGPT.

Muốn thử Auto và Think trên tài khoản của bạn: `scripts/live_test.py` dẫn bạn qua bảy lượt và ghi kết quả. Nó không mở trình duyệt.

## Rủi ro

- Gói chứa mã nguồn của bạn và chịu chính sách dữ liệu của OpenAI ngay khi bạn dán. Bí mật được lọc theo tên tệp và theo mẫu, định dạng lạ có thể lọt. Hãy xem danh sách tệp trước khi đồng ý.
- Gói nằm trong clipboard cho đến khi bạn chép thứ khác.
- Prompt MCP có token. Nó dùng được cho một task, trong một giờ và 300 lần gọi. `/ntl-cancel` thu hồi nó.
- Bản vá chỉ vào worktree trong `~/.local/state/ntl`, không vào repo gốc.

Chi tiết: [docs/security.md](docs/security.md).

## Lỗi thường gặp

| Thông báo | Cách xử lý |
| --- | --- |
| `NOT_TRUSTED` | Chạy `ntl init` trong dự án |
| `COST_GUARD_UNVERIFIED` | Cài bubblewrap. Nếu thông báo nêu tên model, kiểm tra `/etc/opencode`. Nếu nêu loại đăng nhập, xem mục Chi phí |
| `NO_SANDBOX` | Test bị khóa cho đến khi bubblewrap chạy. Xem `ntl doctor` |
| `STALE` | Phản hồi thuộc lượt cũ. Gửi gói mới nhất |
| `RECOVERY` | Lần ghi bị ngắt. Chạy `ntl resume` hoặc `ntl resume --rollback` |
| `MODE_UNAVAILABLE` | Bạn đã báo thiếu chế độ đó. Chọn chế độ kia, hoặc `ntl modes --available think` |

Nhật ký không chứa mã nguồn: `~/.local/state/ntl/tasks/<task>/events.jsonl`.

## Gỡ và quay lại bản cũ

```sh
ntl clean                 # xóa worktree của task đã xong
ntl uninstall --dry-run
ntl uninstall             # giữ tệp bạn đã sửa. --purge xóa cả trạng thái, cấu hình và worktree
```

Quay lại 0.3.0: checkout `11499c0`, build, rồi chạy `target/release/ntl install` của bản đó. Nó đọc được task do bản này ghi.

## Tài liệu

[Kiến trúc](docs/architecture.md) · [Bảo mật](docs/security.md) · [Khảo sát](docs/audit.md) · [Truy vết fork](docs/lineage.md) · [Nghiệm thu](docs/acceptance.md) · [Đóng góp](CONTRIBUTING.md) · [Thay đổi](CHANGELOG.md)

Giấy phép MIT, xem [LICENSE](LICENSE). Thiết kế học từ miuuyy/codex-chatgpt-web, phishbacon/opencode-chatgpt-web và ristiisa/opencode-chatgpt-web, không chép mã: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
