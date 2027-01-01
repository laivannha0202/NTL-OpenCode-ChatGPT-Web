# Dùng V6.2 hằng ngày

`ntl` dưới đây là đường dẫn tới binary V6.2, ví dụ `./ntl` trong gói đã giải nén. Nó chạy cạnh bản cũ, không đổi PATH, không sửa OpenCode thường. Không cần GitHub, OMP hay trang quản trị.

## Lần đầu trên máy

Đã dùng V6 hoặc V6.1: đăng nhập, tunnel, khóa và đoạn chat cũ dùng tiếp được. Đóng OpenCode rồi dùng luôn, bỏ qua phần này.

1. `ntl setup`, tự đăng nhập ChatGPT Free trong cửa sổ riêng.
2. Tạo tunnel và plugin: [tunnel.vi.md](tunnel.vi.md). Để quyền của plugin `ntl` là **Allow all** thì ChatGPT không hỏi lại ở từng lần gọi tool.
3. Mỗi chế độ cần bạn xác nhận một lần, có hạn 7 ngày: `ntl go think --trial`, gửi một câu, nhìn đoạn chat xem có đúng là Think không, rồi `ntl modes --trial think --saw think`. Auto làm tương tự.

## Mỗi ngày

```sh
cd dự-án
ntl go            # chế độ dùng gần nhất ở repo này. Chọn sẵn: ntl go auto, ntl go think
```

Cả **GPT Web Free Auto** và **GPT Web Free Think** đều có trong `/models`. Đổi qua lại ngay trong cửa sổ đang mở.

- Mỗi chế độ là một đoạn chat, một việc, một worktree và một bản vá riêng. Think không biết bạn đã nói gì với Auto. Muốn chuyển tiếp thì tự viết lại phần cần thiết.
- Đổi chế độ khi một yêu cầu đang chạy: yêu cầu đó vẫn đi hết ở chế độ cũ. Lựa chọn mới có tác dụng từ câu sau.
- Chế độ không có trong `/models`: lời xác nhận thiếu hoặc quá 7 ngày. Lúc mở, `ntl go` in lệnh cần chạy. Hết hạn khi đang mở thì câu kế tiếp bị giữ lại kèm lý do, không gửi đi đâu.

Repo mới: `ntl go` cho xem phạm vi chia sẻ rồi hỏi một lần, trả lời `y`. Từ đó ChatGPT tự đọc, sửa và chạy test trong worktree riêng, không hỏi từng bước. Cây chính chỉ đổi khi bạn gõ `/ntl-take`.

| Lúc mở | Auto | Think |
| --- | --- | --- |
| Repo mới | Không thao tác nào ở Brave, nếu tài khoản đã có một đoạn chat NTL ở Auto | Một lần: bật **Think** rồi bấm gửi ở cửa sổ `ntl` mở sẵn |
| Đã ghép, thẻ còn sống | Không | Không |
| Đã ghép, Brave đã đóng | Không. Chờ khoảng 15 đến 30 giây | Không |
| Mất đoạn chat | Như repo mới | Như repo mới, hoặc `/ntl-pair` |
| Hết đăng nhập | `ntl setup`, tự đăng nhập | Như Auto |

Think ở repo mới vẫn cần bạn, vì ChatGPT không cho ứng dụng nào bật Think hay đọc xem nó có đang bật. `ntl` không gửi bằng Auto rồi ghi là Think.

Để Brave mở lại đúng một cửa sổ thay vì mọi cửa sổ cũ: một lần cho mỗi phiên, ở cửa sổ ChatGPT bấm Ctrl+L, Ctrl+C, rồi gõ `/ntl-chat` trong OpenCode.

## Ví dụ: sửa giao diện từ ảnh

Chụp màn hình vào clipboard, trong OpenCode bấm Ctrl+V cho tới khi thấy `[Image 1]`, rồi gõ:

```text
Ảnh là trang chủ ở điện thoại. Menu tràn ra ngoài và chữ quá nhạt. Sửa CSS cho vừa màn hình 390 px, không đổi nội dung, chạy lại test rồi tóm tắt.
```

Dưới câu trả lời có tệp đã đổi, kết quả test và chỗ giữ bản vá. Xem lại: `/ntl-report`. Đưa vào dự án: `/ntl-take`, đọc diff, rồi gõ đúng dòng lệnh nó in ra.

## Trong OpenCode

| Muốn | Làm |
| --- | --- |
| Gửi ảnh, PDF | Ctrl+V hoặc thả tệp. Không được thì `/ntl-paste` |
| Xem, thêm, bỏ tệp sắp gửi | `/ntl-files`, `/ntl-files add ảnh.png`, `/ntl-files remove all` |
| Tệp trong khay được chọn khi còn ở chế độ kia | `/ntl-files use` để gửi chúng cho chế độ đang chọn |
| Câu trả lời, test, diff của chế độ đang chọn | `/ntl-report` |
| Đưa bản vá vào cây chính | `/ntl-take`. Cây chính đã đổi thì test chạy lại trên bản ghép trước khi ghi |
| Hai việc cùng sửa một tệp | `/ntl-take` báo `CONFLICT`. Xem cả hai rồi chọn: thêm `--prefer` |
| Hủy | Esc hai lần |
| Ghép lại khi đoạn chat đã mất | `/ntl-pair` trong lúc yêu cầu đang chờ |
| Có gì không ổn | `/ntl-modes`, `/ntl-doctor live`, rồi [recovery.vi.md](recovery.vi.md) |

Nhiều dự án: mở mỗi dự án một terminal. Mặc định hai yêu cầu chạy cùng lúc, thừa thì xếp hàng. Đổi: `ntl settings parallel 3`.

## Quản lý

```sh
ntl dashboard start            # trang quản trị trên máy này, không bắt buộc
ntl profile list               # đổi tài khoản thủ công: profiles.vi.md
ntl cost                       # cách ly của lần mở gần nhất
ntl clean                      # xóa worktree của việc đã xong
ntl tunnel stop                # ngắt mọi đường vào máy
ntl browser close              # đóng Brave của NTL, giữ đăng nhập
```

Gõ `opencode` như thường vẫn là OpenCode của bạn, với provider của bạn, và **không** được `ntl` bảo vệ chi phí. Chỉ `ntl go` và `ntl open` có lớp đó.

Về 0.6.1: đóng OpenCode, rồi chạy `tunnel start` bằng binary 0.6.1. Dữ liệu dùng chung, không phải ghép lại. Chi tiết: [update.vi.md](update.vi.md). Đã thử tới đâu: [v6-2-matrix.md](v6-2-matrix.md).
