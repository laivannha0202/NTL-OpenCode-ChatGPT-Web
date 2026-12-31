# Trạng thái 12 mục V3

Sinh từ `docs/v3-report.json` bằng `scripts/check_report.py --write`. Đừng sửa tay.

Đo ngày 2026-12-30, trên CaramOS 1.7.0.4 x86_64, i9-8950HK, OpenCode 2.6.7, tunnel-client 0.0.23.

Tổng: 3 PASS, 8 PARTIAL, 1 BLOCKED, 0 FAIL, 0 UNKNOWN = 12.

| Mục | Nội dung | Trước | Kết quả sau | Bằng chứng | Trạng thái | Vướng | Việc tiếp |
| --- | --- | --- | --- | --- | --- | --- | --- |
| P0-01 | Provider và chọn model | Không có mục nào trong /models. TUI chỉ thử Auto | /models trống trong ntl open. Hai phiên TUI thật, một Auto và một Think, chạy MANUAL với phản hồi mẫu | local_integration, mock | **PARTIAL** | Không có nguồn suy luận hợp lệ để đăng ký | Đăng ký provider trong server.ts khi OpenAI công bố giao diện |
| P0-02 | OpenCode gửi lượt tới ChatGPT Web Free | Ghi là không tìm thấy API | Tài liệu OpenAI ghi quyền Sign in with ChatGPT không gồm hội thoại ChatGPT. Không có lượt thật nào | static | **BLOCKED** | OpenAI không công bố giao diện này | Kiểm tra lại các URL trong docs/v3-transport.md khi có thông báo mới |
| P0-03 | MCP từ ChatGPT Free và quyền ghi | 7 test với client riêng. Một ping đủ để báo WEB_MCP | Đủ các bước với client giả. Nguồn gọi và gói Free: UNKNOWN | local_integration, mock | **PARTIAL** | Cần tài khoản có Add custom MCP server | Bạn làm theo docs/tunnel.vi.md, phần repo mồi |
| P0-04 | Chặn phát sinh tiền | ntl open --chatgpt gửi 6 yêu cầu bằng khóa giả đã lưu trong OpenCode | 6 nguồn khóa giả: đối chứng đều có yêu cầu, strict 0, --chatgpt 0. Hóa đơn thật UNKNOWN | local_integration | **PASS** | – | – |
| P1-01 | Streaming và hủy | Không streaming. Hủy yêu cầu MCP không dừng test | Hủy đạt ở MCP và MANUAL. streaming=false | local_integration | **PARTIAL** | Không có nguồn stream, xem P0-02 | Làm cùng P0-02 |
| P1-02 | Auto và Think qua nhiều lượt | Chế độ lưu theo dự án, lẫn giữa các phiên | Auto, Think, Auto qua các tiến trình riêng giữ đúng yêu cầu. Xác nhận từ ChatGPT: UNKNOWN | local_integration | **PARTIAL** | ChatGPT không cung cấp tín hiệu chế độ cho ứng dụng ngoài | Bạn thử thật và ghi bằng ntl apply --saw-mode |
| P1-03 | Hỏi tiếp và context | Không hỏi tiếp được trên task đã xong | Ba lượt đạt với phản hồi mẫu, cả khi hủy, khởi động lại, hai phiên, hai repo cùng tên, vượt cỡ gói | local_integration, mock | **PARTIAL** | Chưa thử với đoạn chat thật. Compaction của OpenCode chưa thử vì profile không có model | Bạn chạy ba lượt theo docs/acceptance.md |
| P1-04 | Secure MCP Tunnel | Lệnh chép từ tài liệu, chưa chạy | 16 kiểm tra đạt, gồm mất kết quả sau khi ghi và chết giữa lúc test. Tunnel thật chưa thử | local_integration, mock | **PARTIAL** | Cần tunnel và runtime key của bạn | Bạn làm theo docs/tunnel.vi.md |
| P1-05 | Benchmark repo lớn | Chỉ đo 3 tệp | RSS đỉnh 9,7 MiB, CPU rảnh 0,0%, status p95 cao nhất 7,9 ms | local_integration | **PASS** | – | – |
| P1-06 | GitHub Actions CI | Không có workflow | CI cục bộ đạt, commit ghi trong docs/ci-local-v3.json. GitHub từ chối khởi động cả 6 job | static, local_integration | **PARTIAL** | Tài khoản GitHub bị khóa do thanh toán | Chạy scripts/ci-local.sh trước mỗi lần push. Khi tài khoản mở khóa, bấm chạy workflow CI |
| P1-07 | README và tài liệu | Chỉ có README.vi.md, chưa có README.md | Mọi lệnh con, cờ ntl và liên kết nội bộ khớp. Bước cần tài khoản được ghi là chưa chạy | static | **PASS** | – | – |
| P1-08 | Gói Linux x86_64 | Chỉ build từ mã nguồn | Build local: cài, nâng cấp từ 0.1.0, cài lại, gỡ đều đạt. CI artifact và GitHub Release chưa có | local_integration | **PARTIAL** | Chưa được phép xuất bản | Sau khi merge: tạo environment release có người duyệt, rồi tag v0.3.0 |

## Theo chế độ

| | Auto | Think |
| --- | --- | --- |
| **Mức đạt** | MANUAL | MANUAL |
| Có trong /models | Không (không có nguồn suy luận) | Không (không có nguồn suy luận) |
| Khởi tạo từ TUI, không slash command | Không (phải dùng /ntl) | Không (phải dùng /ntl) |
| ChatGPT xác nhận chế độ | UNKNOWN (không có tín hiệu) | UNKNOWN (không có tín hiệu) |
| Phản hồi thật | Không (chỉ phản hồi mẫu) | Không (chỉ phản hồi mẫu) |
| MCP từ tài khoản Free | UNKNOWN (chỉ control plane giả) | UNKNOWN (chỉ control plane giả) |
| Diff được kiểm soát | Có (TUI, phản hồi mẫu) | Có (TUI, phản hồi mẫu) |
| Đỏ rồi xanh | Có (TUI, phản hồi mẫu) | Có (TUI, phản hồi mẫu) |
| Lượt tiếp theo | Có (TUI, phản hồi mẫu) | Có (TUI, phản hồi mẫu) |
| Không gọi model trả phí | Có (0 yêu cầu tới bẫy) | Có (0 yêu cầu tới bẫy) |
| Streaming | Không (không có nguồn stream) | Không (không có nguồn stream) |
| Người dùng xác nhận nguồn | Không (chưa ai xác nhận) | Không (chưa ai xác nhận) |
| Tự ghi không cần duyệt | Không (mặc định duyệt từng hash) | Không (mặc định duyệt từng hash) |
| Hóa đơn | UNKNOWN (không xem được) | UNKNOWN (không xem được) |

“Có” trong bảng này kèm nguồn trong ngoặc. Phản hồi mẫu và client giả không tính cho FULL.
