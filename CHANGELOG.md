# Changelog

## 0.3.0 (chưa phát hành)

Bản xem trước. Chỉ gồm MANUAL và WEB_MCP. Không có model ChatGPT Web trong `/models`.

### Thay đổi cách dùng

- `ntl open` dùng profile OpenCode riêng và không có mạng ngoài loopback. Cấu hình, đăng nhập và lịch sử OpenCode của bạn không hiện ở đó. Cần bubblewrap.
- `ntl open` từ chối `--server` và các lệnh con quản lý dịch vụ dùng chung.
- Từ gói thứ hai, tệp không đổi không được gửi lại. Hãy dán vào cùng đoạn chat.
- Token MCP hết hạn sau một giờ hoặc 300 lần gọi. Trước đây nó sống bằng task, tối đa bốn giờ.
- `ntl doctor --live` chỉ báo WEB_MCP khi bạn xác nhận nguồn gọi và đã thấy đủ đọc, ghi, test. Trước đây một lần `ping` từ bất kỳ client nào cũng đủ.

### Thêm

- `ntl follow` và `/ntl-follow`: hỏi hoặc sửa tiếp trên task đã xong, kèm dòng đã đổi và kết quả test thật.
- `ntl modes` và `/ntl-modes`: trạng thái Auto và Think, lựa chọn riêng theo phiên. Chế độ bạn báo thiếu bị từ chối, không tự đổi.
- `ntl cost`: bằng chứng chi phí của lần `ntl open` gần nhất.
- `ntl probe`: repo mồi để thử MCP từ ChatGPT thật.
- `ntl init --auto-path`: giới hạn nơi bản vá MCP được tự áp dụng.
- Hủy một yêu cầu MCP dừng đúng test đang chạy, không hủy cả task. Client biến mất thì test cũng dừng.

### Sửa

- `ntl open --chatgpt` dùng API key đã lưu trong OpenCode, nên có thể phát sinh phí. Nay nó dùng kho đăng nhập riêng và không mở nếu ở đó có API key.
- Hai phiên OpenCode trong cùng dự án dùng lẫn chế độ của nhau.
- `ntl report` giữ chế độ xác nhận của lượt trước cho lượt sau.
- Quét bí mật chậm trên tệp có chữ tiếng Việt.

## 0.1.0

Bản đầu, commit `2b95c62`.
