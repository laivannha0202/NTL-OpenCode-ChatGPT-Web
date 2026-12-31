# Trang quản trị

```sh
ntl dashboard start       # mở trên 127.0.0.1, ưu tiên cổng 8787, và mở trình duyệt với liên kết đăng nhập một lần
ntl dashboard open        # xin liên kết mới
ntl dashboard status
ntl dashboard stop
```

Không bắt buộc dùng. Nó là một tiến trình riêng nên hỏng hay tắt không ảnh hưởng OpenCode.

- Chỉ nghe ở 127.0.0.1 và không đi qua tunnel.
- Liên kết đăng nhập dùng một lần trong 60 giây. Phiên hết sau 8 giờ, hoặc 60 phút không dùng.
- Phiên mới chỉ được xem. Bật công tắc mở khóa trong trang để thao tác, tự khóa lại sau 15 phút.
- Trang không hiện khóa, mã ghép, liên kết đoạn chat, yêu cầu hay câu trả lời. Khóa chỉ nhập được trong terminal bằng `ntl tunnel setup`.
- Nút dừng khẩn cấp ngắt tunnel và hủy các task đang chạy.

Trong 60 giây đó, chương trình khác chạy trên máy có thể thấy liên kết trong danh sách tiến trình.
