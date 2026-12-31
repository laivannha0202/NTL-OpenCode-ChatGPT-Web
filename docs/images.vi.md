# Ảnh, PDF và tệp

Trong OpenCode: Ctrl+V để dán ảnh, hoặc thả tệp vào terminal. Có nhãn `[Image 1]` hay `[PDF 1]` trong ô nhập là đã nhận. Xóa nhãn để bỏ tệp.

Terminal không chuyển Ctrl+V, hoặc muốn xem lại trước khi gửi: dùng khay của phiên trong một terminal khác. Mã phiên lấy từ `ntl modes`.

```sh
ntl attach --session ses_… paste
ntl attach --session ses_… add ảnh.png tài-liệu.pdf
ntl attach --session ses_… list
ntl attach --session ses_… remove all
```

Tệp trong khay đi cùng yêu cầu kế tiếp của phiên đó, hết hạn sau 1 giờ.

- Nhận PNG, JPEG, WebP, PDF và tệp chữ. Loại tệp xét theo nội dung, không theo tên.
- Tối đa 8 tệp, 12 MiB mỗi tệp, 40 megapixel mỗi ảnh, 10 trang PDF.
- Ảnh được giải mã trong sandbox không mạng, xoay đúng chiều, bỏ metadata và thu nhỏ còn tối đa 1568 px mỗi cạnh. Chữ rất nhỏ có thể mất.
- PDF được gửi thành ảnh từng trang kèm chữ trích ra. Cần gói `poppler-utils`.
- ChatGPT tự lấy từng tệp bằng tool `view_attachment`. Tệp bị xóa khỏi máy khi lượt kết thúc.
- `ntl` không nhận ra bí mật nằm trong ảnh. Hãy tự xem ảnh trước khi gửi.
