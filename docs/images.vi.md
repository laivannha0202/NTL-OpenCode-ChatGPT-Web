# Ảnh, PDF và tệp

Trong OpenCode: Ctrl+V để dán ảnh, hoặc thả tệp vào terminal. Có nhãn `[Image 1]` hay `[PDF 1]` trong ô nhập là đã nhận. Xóa nhãn để bỏ tệp.

Terminal không chuyển Ctrl+V: sao chép ảnh rồi gõ `/ntl-paste`. `/ntl-files` cho xem tệp nào sẽ đi, theo đúng thứ tự; `/ntl-files add ảnh.png` thêm, `/ntl-files remove all` bỏ hết. Tệp dán thẳng luôn đứng trước tệp trong khay.

Cùng khay đó từ một terminal khác, với mã phiên lấy từ `ntl modes`:

```sh
ntl attach --session ses_… paste
ntl attach --session ses_… add ảnh.png tài-liệu.pdf
ntl attach --session ses_… list
ntl attach --session ses_… remove all
```

Tệp thêm trong OpenCode nhớ chế độ đang chọn lúc đó. Đổi chế độ rồi gửi thì yêu cầu bị giữ lại với `TRAY_MODE`: `/ntl-files use` để gửi chúng cho chế độ mới, hoặc `/ntl-files remove all`.

Tệp trong khay đi cùng yêu cầu kế tiếp của phiên đó, hết hạn sau 1 giờ. Yêu cầu bị từ chối hay máy sập trước khi nhận thì tệp vẫn còn trong khay.

- Nhận PNG, JPEG, WebP, PDF và tệp chữ. Loại tệp xét theo nội dung, không theo tên.
- Giới hạn cho cả tệp dán thẳng lẫn khay của một yêu cầu: 8 tệp, 12 MiB mỗi tệp, 32 MiB tổng cộng theo cỡ tệp gốc, 40 megapixel mỗi ảnh, 10 trang mỗi PDF, 40 trang PDF tổng cộng.
- Ảnh được giải mã trong sandbox không mạng, xoay đúng chiều, bỏ metadata và thu nhỏ còn tối đa 1568 px mỗi cạnh. Chữ rất nhỏ có thể mất.
- PDF được gửi thành ảnh từng trang kèm chữ trích ra. Cần gói `poppler-utils`.
- ChatGPT tự lấy từng tệp bằng tool `view_attachment`. OpenCode hiện `ĐÃ MỞ TỆP: 1/2`, và nêu tên tệp nó không mở. Tệp bị xóa khỏi máy khi lượt kết thúc.
- `ntl` không nhận ra bí mật nằm trong ảnh. Hãy tự xem ảnh trước khi gửi.
