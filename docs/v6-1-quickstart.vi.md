# Dùng V6.1 trong 5 phút

Thay `ntl` bằng đường dẫn tới binary V6.1, ví dụ `./ntl` trong gói đã giải nén. Bản này chạy cạnh V6, không đổi PATH, không sửa OpenCode thường.

## Một lần cho mỗi máy

Đã dùng V6: đăng nhập, tunnel, khóa và phiên cũ dùng tiếp được, chỉ làm bước 3.

1. `ntl setup`, tự đăng nhập ChatGPT Free trong cửa sổ riêng.
2. Tạo tunnel và plugin: [tunnel.vi.md](tunnel.vi.md).
3. Từ V6 lên: đóng OpenCode, `ntl tunnel start`.

## Hằng ngày

```sh
cd dự-án
ntl go auto          # hoặc: ntl go think. Lần sau chỉ cần: ntl go
```

Repo mới: đọc phạm vi chia sẻ rồi trả lời `y`. Sau đó gõ yêu cầu như trong OpenCode bình thường.

| Lúc mở | Auto | Think |
| --- | --- | --- |
| A. Repo chưa ghép | Không phải làm gì thêm, nếu tài khoản đã có ít nhất một đoạn chat NTL. Chưa có thì bấm Enter một lần ở cửa sổ `ntl` mở | Bấm **Think** rồi nút gửi ở cửa sổ `ntl` mở |
| B. Thẻ đang sống | Không | Không |
| C. Brave đã đóng | Không, chờ khoảng 15 đến 50 giây | Không |
| D. Đoạn chat cũ đã mất | Như A | Như A |
| D. Mất đăng nhập ChatGPT | Tự đăng nhập lại: `ntl setup` | Như Auto |

Ở Auto, phiên mới chạy trong một đoạn chat mới do một thẻ đang mở gửi hộ. ChatGPT không cho biết đoạn chat đó chạy chế độ nào, nên `ntl` ghi `UNKNOWN`. Think thì không gửi hộ: không có cách chính thức nào để chọn Think thay bạn.

Gõ `opencode` như thường thì vẫn là OpenCode của bạn, với provider của bạn. Chỉ `ntl go` và `ntl open` có lớp chặn chi phí.

## Trong OpenCode

| Muốn | Làm |
| --- | --- |
| Gửi ảnh hay PDF | Ctrl+V hoặc thả tệp. Terminal không nhận: `/ntl-paste` |
| Xem, thêm, bỏ tệp sắp gửi | `/ntl-files`, `/ntl-files add ảnh.png`, `/ntl-files remove all` |
| Xem câu trả lời, test và diff, kể cả sau khi mở lại máy | `/ntl-report` |
| Đưa bản vá vào cây chính | `/ntl-take`, đọc diff, gõ lại lệnh kèm hash nó in ra |
| Đoạn chat cũ đã mất, muốn ghép tay | `/ntl-pair` |
| Dùng đúng một skill | Viết `@sua-loi` trong yêu cầu |
| Hủy | Esc hai lần |

## Quản lý

```sh
ntl dashboard start            # trang quản trị trên máy này
ntl dashboard allow 123456     # số hiện trên trang, để được bấm nút
ntl profile list
ntl tunnel status              # other_build: true nghĩa là tunnel còn chạy bản khác
ntl tunnel stop                # ngắt mọi đường vào máy
```

Về V6: đóng OpenCode, rồi chạy `tunnel start` bằng binary V6. Dữ liệu dùng chung, không phải ghép lại. Chi tiết: [update.vi.md](update.vi.md).
