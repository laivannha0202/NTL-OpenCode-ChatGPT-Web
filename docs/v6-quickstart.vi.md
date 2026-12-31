# Dùng V6 trong 5 phút

Bản V6 chạy cạnh bản cũ. Không cài toàn cục, không sửa OpenCode thường. Thay `ntl` dưới đây bằng đường dẫn tới binary V6, ví dụ `./ntl` trong gói đã giải nén.

## Một lần cho mỗi máy

Đã dùng 0.5.x thì bỏ qua: đăng nhập, tunnel, khóa và phiên đã ghép dùng tiếp được. Chỉ cần làm bước 3.

1. `ntl setup`, tự đăng nhập ChatGPT trong cửa sổ riêng.
2. Tunnel và plugin: [tunnel.vi.md](tunnel.vi.md).
3. Nâng từ 0.5.x: `ntl tunnel start`, `ntl browser open --plugins`, **Manage**, chọn **ntl**, bấm **Refresh tools**.

## Một lần cho mỗi repo và mỗi chế độ

```sh
cd dự-án
ntl go auto --dry-run     # xem quyền sẽ xin và test đề xuất, không lưu gì
ntl go auto
```

1. Repo mới: đọc phạm vi chia sẻ, trả lời `y`.
2. Gõ yêu cầu. `ntl` mở một cửa sổ ChatGPT với dòng ghép đã điền sẵn.
   - Auto: bấm **Enter** ở cửa sổ đó.
   - Think: bấm **Think** cho sáng lên, rồi bấm **nút mũi tên**. Đừng bấm Enter: con trỏ đang ở nút Think nên Enter sẽ tắt nó.
3. Sau câu trả lời đầu: trong cửa sổ ChatGPT bấm Ctrl+L, Ctrl+C, rồi gõ `/ntl-chat` ở OpenCode. Từ đó `ntl` tự mở lại đúng đoạn chat khi cần.
4. Lần đầu của mỗi chế độ trên tài khoản: `ntl modes --trial auto --saw auto`, sau khi bạn nhìn thấy đoạn chat đã chạy chế độ nào.

## Hằng ngày

```sh
cd dự-án
ntl go                    # chế độ vừa dùng ở repo này. Hoặc: ntl go auto, ntl go think
```

Gõ, chờ, đọc kết quả. Không cần chạm cửa sổ ChatGPT. Đóng nó, che nó hay thu nhỏ nó đều được: lần sau `ntl` tự đưa lại, chậm hơn khoảng nửa phút tới một phút.

| Muốn | Làm trong OpenCode |
| --- | --- |
| Gửi ảnh hay PDF | Ctrl+V, hoặc thả tệp vào terminal. Terminal không nhận: [images.vi.md](images.vi.md) |
| Xem diff và kết quả test | `/ntl-report` |
| Đưa bản vá vào cây chính | `/ntl-take`, đọc diff, rồi gõ lại lệnh kèm hash nó in ra |
| Đoạn chat cũ đã mất | `/ntl-pair` trong lúc yêu cầu đang chờ |
| Dùng đúng một skill | Viết `@sua-loi` trong yêu cầu |
| Hủy | Esc hai lần |

Ngắt mọi đường vào máy: `ntl tunnel stop`. Trang quản trị: `ntl dashboard start`. Quay về bản cũ: [update.vi.md](update.vi.md).
