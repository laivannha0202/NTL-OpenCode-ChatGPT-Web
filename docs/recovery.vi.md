# Khi thẻ, tunnel hay máy bị ngắt

| Bạn thấy | Nghĩa là | Làm gì |
| --- | --- | --- |
| `ĐANG NỐI LẠI` | Thẻ vắng, `ntl` đang mở lại đoạn chat đã lưu | Chờ. Yêu cầu còn trên máy và chỉ gửi một lần |
| `CHỜ THẺ` | 20 giây chưa thấy thẻ | Thường tự xong trong một phút. Không thì đưa đoạn chat lên trước và cuộn xuống cuối |
| `CHƯA MỞ ĐƯỢC cửa sổ ChatGPT` | Có lý do kèm theo, ví dụ không có màn hình | Theo lý do đó |
| `CẦN GHÉP LẠI` | Đoạn chat cũ không trở lại sau 2 phút | Dán dòng mã, hoặc `/ntl-pair` để mở cửa sổ ghép mới |
| `XẾP HÀNG` | Đủ số yêu cầu đang chạy | Chờ, hoặc `ntl settings parallel 3` |
| `USER_ACTION_REQUIRED` | ChatGPT không nhận tin tự động | Bấm nút Gửi trong thẻ |
| `DELIVERY_UNKNOWN` | Không rõ tin đã vào chat chưa | Xem đoạn chat. Có rồi thì chờ, chưa có thì Esc và gõ lại. `ntl` không tự gửi lại |
| `ChatGPT im lặng đã 90 giây` | Nó còn đang nghĩ, hoặc đã viết xong trong chat mà câu trả lời không về | Xem đoạn chat. Đã viết xong thì gõ ở đó: `Gọi submit_reply với câu trả lời vừa viết` |
| `câu trả lời không về tới đây` | Mã đã sửa và test đạt, chỉ thiếu lời giải thích | Dùng kết quả ngay bên dưới. Lời giải thích nằm trong đoạn chat |
| `REMOTE_CANCEL_UNKNOWN` | Đã hủy trên máy, ChatGPT có thể còn viết | Bấm Dừng trên web, rồi bấm nút trong thẻ |

Máy ngủ rồi thức khi OpenCode đang mở: `ntl` kiểm tra tunnel ngay và thay nó nếu OpenAI không trả lời trong 25 giây. Lần gần nhất nằm trong `~/.local/state/ntl/tunnel/wake.json`.

## Vì sao thẻ tắt

ChatGPT tháo thẻ nằm ngoài vùng nhìn sau khoảng 4 phút, dù cửa sổ vẫn mở. Vì vậy mỗi câu trả lời mang theo một thẻ mới ở cuối đoạn chat, nơi trang mở ra khi tải lại, và các thẻ cũ còn sống trực thay nhau. Đã đo tới đâu: [v6-matrix.md](v6-matrix.md).

Không muốn `ntl` tự mở cửa sổ: `ntl settings recover_windows off`. Muốn nó đóng các cửa sổ chat đã lưu địa chỉ khi thoát OpenCode: `ntl settings close_windows on`.
