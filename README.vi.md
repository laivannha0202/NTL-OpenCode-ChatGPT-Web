# NTL-OpenCode-ChatGPT-Web

`ntl` nhận bản vá do ChatGPT Web viết, kiểm tra, áp dụng trong một Git worktree riêng và chạy test trong sandbox. Bạn điều khiển nó trong OpenCode 2.x bằng các lệnh `/ntl…`, hoặc bằng dòng lệnh. Tác giả: Lại Văn Nhã. [English](README.md)

## V6.2.2 (0.6.7)

Trong `opencode` chính chủ, gõ **`/ntl-auto`** ở ô trống rồi Enter. Chờ hiện **GPT Web Free Auto** trước khi nhập yêu cầu. Lệnh mở phiên OpenCode riêng có bảo vệ ngay trên terminal đó, không chuyển nháp từ phiên ngoài. Thoát phiên Auto sẽ quay về OpenCode thường, nơi các provider khác vẫn có thể tính phí.

Chỉ dùng Auto: đặt `ntl settings auto_only on` một lần, sau đó gõ `ntl-oc` trong dự án Git. Lựa chọn Think cũ không còn ảnh hưởng, lịch sử vẫn giữ nguyên. `ntl settings auto_only off` trả lại danh sách hai chế độ. OpenCode chạy độc lập dưới rào mạng NTL, không dùng server chung.

`ntl settings think_only on` chỉ hiện Think trong `ntl-oc`, chặn cả Auto được nhớ từ phiên cũ. Hiện đây là chế độ **chỉ cục bộ**: không gửi, không cấp quyền cho repo mới, không có mức “max”. Dùng `off` để bỏ giới hạn.

`ntl settings hands_free on` cho phép `ntl go` tương tác ở đúng thư mục gốc Git mới tự thiết lập quyền chia sẻ và test sandbox khi đường Web được bật. Chỉ tự áp bản vá mới khi đã nhận lời cuối, mở đủ tệp đính kèm, có test và mọi test đều đạt trên đúng diff, quyền ghi tự động còn hiệu lực và không xung đột. Không tự commit. Tắt bằng `ntl settings hands_free off`. Không thay quyền của dịch vụ.

Auto có thể nhận việc qua MCP ngay trong lượt ghép, sau khi đúng chat đích xác nhận mã một lần. Không đăng thêm tin Web. Nếu thẻ chưa từng nạp, câu hỏi tiếp có thể mở chat riêng với ngữ cảnh của cùng task. Think vẫn cần bằng chứng từng tin.

`ntl-oc` mở OpenCode có bảo vệ. Phiên mới ưu tiên ghép qua thẻ đang hiển thị. Nếu host từ chối lưu trạng thái, thẻ đang mở vẫn có thể nhận việc.

[Cài gói và quay lui](docs/update.vi.md) · [Ma trận và lệnh nghiệm thu](docs/v6-2-2.md). Chạy `ntl go auto` trong repo đã cấp quyền. `ntl opencode-status` chỉ đọc; `ntl opencode-check` kiểm bằng profile mồi. Think chưa thể gửi nếu không có xác nhận theo tin.

Gõ một yêu cầu trong OpenCode. ChatGPT Web Free của bạn đọc repo, lập kế hoạch, sửa trong một worktree riêng, chạy test trong sandbox, và câu trả lời kèm bằng chứng hiện ngay tại đó. Bắt đầu nhanh: [docs/v6-2-quickstart.vi.md](docs/v6-2-quickstart.vi.md).

`ntl go` có **GPT Web Free Auto** và **GPT Web Free Think** trong `/models`. Auto yêu cầu mặc định web, không xác nhận backend. Think giữ yêu cầu tại máy (`WAITING_FOR_THINK`) vì không có bằng chứng cho tin đích. `opencode` thường không có rào mạng của NTL và không được cài provider NTL.

Từng ca đã chạy thật với ChatGPT Free, và phần chưa thử: [docs/v6-2-matrix.md](docs/v6-2-matrix.md).

Dự án không dùng GitHub Actions. Kiểm tra và đóng gói ngay trên máy: [docs/v6-2-local-checks.md](docs/v6-2-local-checks.md).

Cần tài khoản có **Add custom MCP server** và **Tunnel** ở chatgpt.com/plugins. Xác nhận có hạn 7 ngày chỉ ghi nhận một lần dùng trước, không chứng minh chế độ của tin tiếp theo.

Đã thử trên CaramOS 1.7 (nền Ubuntu 24.04, x86_64, XFCE X11), OpenCode 2.7.0, Brave 159, bubblewrap 0.9.0.

## Lần đầu với ChatGPT Web

```sh
ntl setup                            # mở cửa sổ riêng, bạn tự đăng nhập ChatGPT Free
ntl tunnel setup tunnel_…            # sau khi tạo tunnel và khóa theo hướng dẫn
cd dự-án
ntl init --test 'unit=python3 -m unittest discover -s tests'
ntl open --web --trial auto
```

Làm từng bước theo [docs/tunnel.vi.md](docs/tunnel.vi.md). Mỗi repo và mỗi chế độ ghép với một đoạn chat bằng một dòng dán, một lần.

## Hằng ngày

```sh
cd dự-án
ntl go                               # hoặc: ntl go auto, ntl go think
```

Repo mới: `ntl` cho xem phạm vi chia sẻ, đề xuất test rồi hỏi. Thẻ đủ điều kiện chỉ chuyển mã mời vào cuộc trò chuyện mới. Nếu không có, làm theo hướng dẫn ghép trong TUI. Tin ghép không chứa yêu cầu và có thể dùng hạn mức web.

- Thẻ vắng thì `ntl` tự mở lại đoạn chat bạn đã lưu bằng `/ntl-chat`. Chưa lưu thì nó mở lại cửa sổ với các thẻ lần trước.
- `/ntl-take` đưa bản vá đã đạt test vào cây chính, đúng diff bạn đã xem. Không commit.
- `ntl go auto --new` mở phiên sạch. `--pick` để chọn trong các phiên đã ghép.
- Hướng dẫn riêng: [ảnh và PDF](docs/images.vi.md), [khi bị ngắt](docs/recovery.vi.md), [skill và vòng làm việc](docs/skills.vi.md), [trang quản trị](docs/dashboard.vi.md), [hồ sơ tài khoản](docs/profiles.vi.md), [cập nhật](docs/update.vi.md).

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

Với gói đã xác minh, dùng `scripts/install-bundle.py` từ thư mục giải nén để cài có quản lý phiên bản. Cần glibc ghi trong `BUILD.json`. Gói có trong một cây Git không đồng nghĩa với nguồn cập nhật đã ký.

## Dùng không cần tunnel: dán tay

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
| `/ntl-take [hash]` | Xem rồi đưa bản vá vào cây chính |
| `/ntl-chat`, `/ntl-pair` | Nhớ địa chỉ đoạn chat của phiên, ghép đoạn chat mới ngay |
| `/ntl-cancel`, `/ntl-resume [rollback]` | Hủy, tiếp tục, hoặc bỏ lần ghi dở |

Mỗi lệnh có bản CLI tương ứng, thêm `--json` cho máy đọc. Xem `ntl --help`.

Gói thứ hai trở đi không gửi lại tệp không đổi, nên hãy dán vào **cùng đoạn chat**. Nếu đã mở đoạn chat mới: `/ntl-cancel` rồi `/ntl-resume`.

Test cần toolchain ngoài `/usr`: `ntl init --ro-bind /đường/dẫn/toolchain`. Sandbox không có mạng, nên dependency phải có sẵn.

## Chi phí

- `ntl` không gọi API suy luận.
- `ntl open --web` dùng hạn mức ChatGPT Free của bạn: mỗi yêu cầu là một tin nhắn. Đặt tên phiên, `/compact` và subagent của OpenCode không tốn tin nào vì `ntl` tự trả lời hoặc từ chối. Hết hạn mức thì lượt dừng, không tự gửi lại, không đổi chế độ. OpenCode vẫn không có mạng ngoài. Phí của tunnel: tài liệu không nêu, `ntl` ghi UNKNOWN.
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

Cần tài khoản có nút **Add custom MCP server** và một tunnel của OpenAI. Help Center chỉ nêu Business, Enterprise và Edu. Tài khoản Free của chủ repo có nút này vào ngày 2026-12-30, tài khoản khác có thể không. Cách cài, kiểm tra, thu hồi và gỡ: [docs/tunnel.vi.md](docs/tunnel.vi.md). `ntl probe start` tạo repo mồi để bạn thử mà không đụng dự án thật.

Bạn dán prompt một lần. Sau đó `/ntl-status` hiện từng bước ChatGPT làm. Tiến độ đó do `ntl` ghi, còn câu trả lời của ChatGPT nằm ở ChatGPT.

Muốn thử Auto và Think trên tài khoản của bạn: `scripts/live_test.py` dẫn bạn qua bảy lượt và ghi kết quả. Nó không mở trình duyệt.

## Rủi ro

- Gói chứa mã nguồn của bạn và chịu chính sách dữ liệu của OpenAI ngay khi bạn dán. Bí mật được lọc theo tên tệp và theo mẫu, định dạng lạ có thể lọt. Hãy xem danh sách tệp trước khi đồng ý.
- Gói nằm trong clipboard cho đến khi bạn chép thứ khác.
- Với `--web`, ChatGPT được đọc từng phần các tệp đã commit và không nhạy cảm của dự án đang mở. `ntl` liệt kê phạm vi và hỏi bạn trước lần đầu.
- Khóa của tunnel nằm trong `~/.config/ntl/tunnel.key`. Khóa từng dán vào chat hay issue thì phải xóa và tạo lại.
- Prompt MCP có token. Nó dùng được cho một task, trong một giờ và 300 lần gọi. `/ntl-cancel` thu hồi nó.
- Bản vá chỉ vào worktree trong `~/.local/state/ntl`. Repo gốc chỉ đổi khi bạn tự chạy `/ntl-take` với đúng diff đã xem.
- Plugin `ntl` để **Allow all** thì ChatGPT gọi mọi tool của nó mà không hỏi. Quyền ghi vẫn do `ntl` giữ, nhưng nội dung độc hại trong đoạn chat có thể khiến nó đọc các tệp đã chia sẻ của lượt đang chạy.

Chi tiết: [docs/security.md](docs/security.md).

## Lỗi thường gặp

| Thông báo | Cách xử lý |
| --- | --- |
| `NOT_TRUSTED` | Chạy `ntl init` trong dự án |
| `COST_GUARD_UNVERIFIED` | Cài bubblewrap. Nếu thông báo nêu tên model, kiểm tra `/etc/opencode`. Nếu nêu loại đăng nhập, xem mục Chi phí |
| `NO_SANDBOX` | Test bị khóa cho đến khi bubblewrap chạy. Xem `ntl doctor` |
| `STALE` | Phản hồi thuộc lượt cũ. Gửi gói mới nhất |
| `RECOVERY` | Lần ghi bị ngắt. Chạy `ntl resume` hoặc `ntl resume --rollback` |
| `MODE_UNVERIFIED` | Chưa có lượt thật cho chế độ đó, hoặc lời xác nhận đã quá 7 ngày. Xem `ntl modes`, rồi `ntl go auto --trial` nếu repo đã ghép, không thì `ntl open --web --trial auto` |
| `DELIVERY_UNKNOWN`, `REMOTE_CANCEL_UNKNOWN`, `USER_ACTION_REQUIRED` | Xem mục Khi hỏng ở [docs/tunnel.vi.md](docs/tunnel.vi.md) |
| `CONFLICT` trong `/ntl-report` | Tệp đó cũng bị sửa ở phiên khác hoặc ở repo gốc. Tự so hai bản rồi quyết định, `ntl` không ghi đè |
| `NEEDS_CONFIRM` khi mở `--web` | Xem phạm vi chia sẻ, rồi đồng ý hoặc thêm `--yes` |
| `LOGIN_REQUIRED` | `ntl browser open` và đăng nhập lại |
| `MODE_UNAVAILABLE` | Bạn đã báo thiếu chế độ đó. Chọn chế độ kia, hoặc `ntl modes --available think` |

Nhật ký không chứa mã nguồn: `~/.local/state/ntl/tasks/<task>/events.jsonl`.

## Gỡ và quay lại bản cũ

```sh
ntl clean                 # xóa worktree của task đã xong
ntl uninstall --dry-run
ntl uninstall             # giữ tệp bạn đã sửa. --purge xóa cả trạng thái, cấu hình, khóa tunnel và worktree
ntl browser forget        # đăng nhập ChatGPT chỉ bị xóa bằng lệnh này
```

Quay lại 0.5.2: đóng OpenCode rồi chạy `ntl tunnel start` và `ntl go` bằng binary của bản đó. Chi tiết: [docs/update.vi.md](docs/update.vi.md).

## Tài liệu

[Trình duyệt](docs/browser.vi.md) · [Tunnel](docs/tunnel.vi.md) · [Kiến trúc](docs/architecture.md) · [Bảo mật](docs/security.md) · [Khảo sát](docs/audit.md) · [Truy vết fork](docs/v5-lineage.md) · [Nghiệm thu](docs/acceptance.md) · [Đóng góp](CONTRIBUTING.md) · [Thay đổi](CHANGELOG.md)

Giấy phép MIT, xem [LICENSE](LICENSE). Thiết kế học từ miuuyy/codex-chatgpt-web, phishbacon/opencode-chatgpt-web và ristiisa/opencode-chatgpt-web, không chép mã: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
