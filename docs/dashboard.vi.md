# Trang quản trị

```sh
ntl dashboard start       # mở trên 127.0.0.1, ưu tiên cổng 8787, mở trình duyệt rồi hỏi 6 chữ số trang đang hiện
ntl dashboard open        # mở lại trang, hỏi số nếu trình duyệt chưa đăng nhập
ntl dashboard allow 123456  # cho đúng trình duyệt đang hiện số này vào, khi terminal không hỏi
ntl dashboard status
ntl dashboard stop
```

Không bắt buộc dùng. Nó là một tiến trình riêng nên hỏng hay tắt không ảnh hưởng OpenCode.

- Chỉ nghe ở 127.0.0.1 và không đi qua tunnel.
- Địa chỉ trang không mang bí mật. Trình duyệt hiện một số, bạn gõ số đó vào terminal. Số chỉ nói bạn muốn trình duyệt nào, có hiệu lực 3 phút, dùng một lần. Thứ cho phép vào nằm trong cookie HttpOnly của chính trình duyệt đó. Chỉ gõ số bạn tự thấy trên trang.
- Phiên hết sau 8 giờ, hoặc 60 phút không dùng.
- Phiên mới chỉ được xem. Bật công tắc mở khóa trong trang để thao tác, tự khóa lại sau 15 phút.
- Trang không hiện khóa, mã ghép, liên kết đoạn chat, yêu cầu hay câu trả lời. Khóa chỉ nhập được trong terminal bằng `ntl tunnel setup`.
- Nút dừng khẩn cấp ngắt tunnel và hủy các task đang chạy.
