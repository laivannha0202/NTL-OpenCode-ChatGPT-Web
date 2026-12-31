# Cửa sổ trình duyệt của ntl

`ntl` mở Chrome, Chromium, Brave hoặc Edge có sẵn trên máy, với một profile riêng. Bạn tự đăng nhập ChatGPT trong đó. Trình duyệt hằng ngày của bạn không bị dùng tới.

```sh
ntl setup                               # mở cửa sổ, bạn tự đăng nhập
ntl setup --account free                # bạn xác nhận đã đăng nhập gói Free cá nhân
ntl setup --custom-mcp tunnel           # bạn xác nhận đã thấy Add custom MCP server và Tunnel
ntl browser status
ntl browser open                        # những lần sau, đăng nhập còn nguyên
ntl browser close                       # đóng cửa sổ, giữ đăng nhập
ntl browser forget                      # xóa hẳn đăng nhập trên máy này
```

`ntl go` không mở cửa sổ khi thẻ NTL còn sống. Khi cửa sổ đã đóng, nó mở lại với các thẻ lần trước, nhờ tính năng khôi phục của chính trình duyệt.

`ntl setup` chạy lại bao nhiêu lần cũng được. Mỗi lần nó in bước tiếp theo ở dòng `next`.

## Ba kiểu đăng xuất khác nhau

| Muốn | Làm |
| --- | --- |
| Đăng xuất, hoặc đổi sang tài khoản Free khác | Làm trong trang ChatGPT, rồi `ntl setup --account signed-out`. Mọi chế độ đã xác nhận rời khỏi `/models` |
| Gỡ đăng nhập provider của OpenCode | `ntl auth logout --profile chatgpt`. Không liên quan cửa sổ này |
| Xóa mọi thứ cửa sổ đã lưu | `ntl browser close`, rồi `ntl browser forget` |

`ntl uninstall --purge` không xóa profile này.

## ntl biết gì và không biết gì

- `ntl` chỉ bật và tắt tiến trình. Không có cổng điều khiển, không chụp màn hình, không đọc trang, cookie hay tệp trong profile.
- Vì vậy mọi điều về tài khoản là lời của bạn: `USER_CONFIRMED`, không phải đã kiểm chứng. Hết phiên thì bạn báo, `ntl` ghi `LOGIN_REQUIRED`.
- Profile nằm ở `~/.local/share/ntl/browser/chatgpt`, quyền 0700. Nếu đường dẫn là symlink hoặc của người khác, `ntl` từ chối.
- Trình duyệt chạy với sandbox bình thường. Khóa API trong môi trường của bạn không được truyền cho nó.

## Khi hỏng

| Thông báo | Cách xử lý |
| --- | --- |
| Phiên không có màn hình | Bạn đang ở SSH. Mở terminal trên desktop của máy rồi chạy `ntl setup` |
| Không tìm thấy trình duyệt | `ntl setup --browser /đường/dẫn/trình-duyệt`. Bản snap không dùng được vì nó không đọc thư mục ẩn |
| `BUSY` | Một lệnh khác đang mở hoặc đóng cửa sổ. Chờ rồi chạy lại |
| Trình duyệt chưa đóng | Nó đang hỏi bạn điều gì đó. Tự đóng cửa sổ |
