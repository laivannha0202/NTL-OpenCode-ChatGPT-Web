# Khi thẻ, tunnel hay máy bị ngắt

| Bạn thấy | Nghĩa là | Làm gì |
| --- | --- | --- |
| `ĐANG NỐI LẠI` | Thẻ vắng, `ntl` đang mở lại đoạn chat đã lưu | Chờ. Yêu cầu còn trên máy và chỉ gửi một lần |
| `CHỜ THẺ` | 20 giây chưa thấy thẻ | Thường tự xong trong một phút. Không thì đưa đoạn chat lên trước và cuộn xuống cuối |
| `CHƯA MỞ ĐƯỢC cửa sổ ChatGPT` | Có lý do kèm theo, ví dụ không có màn hình | Theo lý do đó |
| `ĐANG MỞ ĐOẠN CHAT MỚI` | Phiên này chưa có đoạn chat, một thẻ khác gửi hộ | Chờ |
| `ĐANG MỞ LẠI cửa sổ` | Brave của NTL đã đóng | Chờ. Quá 45 giây thì `ntl` đưa dòng ghép |
| `MÀN HÌNH ĐANG KHÓA` | Khóa màn hình làm trình duyệt mất card đồ họa, cửa sổ ChatGPT ngừng chạy | Mở khóa. `ntl` tự mở lại rồi gửi |
| `CẦN GHÉP LẠI` | Đoạn chat cũ không trở lại sau 2 phút | Dán dòng mã, hoặc `/ntl-pair` để mở cửa sổ ghép mới |
| `XẾP HÀNG` | Đủ số yêu cầu đang chạy | Chờ, hoặc `ntl settings parallel 3` |
| `USER_ACTION_REQUIRED` | ChatGPT không nhận tin tự động | Bấm nút Gửi trong thẻ |
| `DELIVERY_UNKNOWN` | Không rõ tin đã vào chat chưa | Xem đoạn chat. Có rồi thì chờ, chưa có thì Esc và gõ lại. `ntl` không tự gửi lại |
| `ChatGPT im lặng đã 90 giây` | Nó còn đang nghĩ, hoặc đã viết xong trong chat mà câu trả lời không về | Xem đoạn chat. Đã viết xong thì gõ ở đó: `Gọi submit_reply với câu trả lời vừa viết` |
| `REPLY_MISSING` | Mã đã sửa và test đạt, chỉ thiếu lời giải thích của ChatGPT | Dùng kết quả ngay bên dưới. ChatGPT nộp muộn thì `/ntl-report` có lời đó |
| `CÓ CÂU TRẢ LỜI CHƯA HIỆN` | Câu trả lời về lúc OpenCode đã tắt | `/ntl-report`. Không tốn thêm lượt |
| `TUNNEL ĐANG CHẠY BẢN NTL KHÁC` | Một phiên khác còn giữ bản cũ | Xong phiên kia, `ntl tunnel start` |
| `MODE_UNVERIFIED` khi đang mở | Lời xác nhận chế độ đã quá 7 ngày. Câu đó chưa được gửi | Chọn chế độ kia trong `/models`, hoặc thoát và `ntl go think --trial` |
| `TRAY_MODE` | Tệp trong khay được chọn cho chế độ kia | `/ntl-files use`, hoặc `/ntl-files remove all`, rồi gửi lại |
| `VIỆC NÀY LÀM TRÊN COMMIT CŨ` | Bạn đã commit thêm, còn bản vá trước chưa vào cây chính | `/ntl-take` bản đó, hoặc `ntl go --new` để bắt đầu từ commit mới |
| `/ntl-take` báo không đạt khi ghép | Bản vá đúng trên commit gốc nhưng hỏng cùng mã mới của bạn | Yêu cầu ChatGPT sửa tiếp, hoặc thêm `--prefer` nếu vẫn muốn |
| `REMOTE_CANCEL_UNKNOWN` | Đã hủy trên máy, ChatGPT có thể còn viết | Bấm Dừng trên web, rồi bấm nút trong thẻ |

Máy ngủ rồi thức khi OpenCode đang mở: `ntl` kiểm tra tunnel ngay và thay nó nếu OpenAI không trả lời trong 25 giây. Lần gần nhất nằm trong `~/.local/state/ntl/tunnel/wake.json`.

Tắt OpenCode giữa lượt: việc sửa dừng lại, tool đến muộn bị từ chối. Lời ChatGPT nộp sau đó được giữ 7 ngày trên máy, trừ khi bạn đã hủy bằng Esc.

## Vì sao thẻ tắt

ChatGPT tháo thẻ nằm ngoài vùng nhìn sau khoảng 4 phút, dù cửa sổ vẫn mở. Vì vậy mỗi câu trả lời mang theo một thẻ mới ở cuối đoạn chat, nơi trang mở ra khi tải lại, và các thẻ cũ còn sống trực thay nhau. Đã đo tới đâu: [v6-matrix.md](v6-matrix.md).

Không muốn `ntl` tự mở cửa sổ: `ntl settings recover_windows off`. Muốn nó đóng các cửa sổ chat đã lưu địa chỉ khi thoát OpenCode: `ntl settings close_windows on`.
