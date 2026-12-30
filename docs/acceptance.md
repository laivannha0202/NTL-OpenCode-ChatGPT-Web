# Nghiệm thu

Chạy lại: `scripts/verify.sh`. Không có ChatGPT trong bất kỳ kiểm tra nào dưới đây. Mức đạt cao nhất: **MANUAL**, với phản hồi mẫu.

## Theo chế độ

| Mục | Auto | Think |
| --- | --- | --- |
| Hiển thị trong /models | Không, cố ý | Không, cố ý |
| Khởi tạo lượt ChatGPT từ OpenCode | BLOCKED | BLOCKED |
| Xác nhận mode | `unknown` | `unknown` |
| Nhận kết quả từ ChatGPT thật | UNKNOWN | UNKNOWN |
| Streaming | Không | Không |
| MCP đọc, ghi từ ChatGPT | UNKNOWN | UNKNOWN |
| Tạo gói, vá, test đỏ rồi xanh với phản hồi mẫu | PASS trong TUI | PASS qua CLI, chưa thử trong TUI |
| Follow-up trong cùng chat | UNKNOWN | UNKNOWN |
| Thao tác tay mỗi vòng | dán, gửi, Copy, `/ntl-apply` | như trên, cộng chọn Think |
| ntl gọi API suy luận | 0 | 0 |
| Bằng chứng phí | UNKNOWN | UNKNOWN |

## Kịch bản

| ID | Kết quả | Bằng chứng |
| --- | --- | --- |
| T01 | PASS một phần | Plugin nạp, provider có sẵn còn nguyên, `ntl open` không tự chọn model trả phí. Không có hai mục Auto, Think trong /models |
| T02 | BLOCKED | Cần ChatGPT |
| T03 | BLOCKED | Cần ChatGPT. Không giả lập lỗi DOM vì dự án không có adapter DOM |
| T04 | PASS với phản hồi mẫu | `opencode_test.py`, `red_then_green_without_touching_the_original` |
| T05 | PASS một phần | Hủy, phản hồi muộn, dự án khác. Hỏi tiếp cần ChatGPT |
| T06 | PASS một phần với client giả | Chưa duyệt, mất kết nối, timeout, token hết hạn. Rate limit, mất Think, tunnel sai workspace chưa thử |
| T07 | PASS cho phần ứng dụng | Provider bẫy nhận 0 yêu cầu. Đối chứng cho thấy bẫy bắt được prompt thường. Phí tài khoản UNKNOWN |
| T08 | PASS | Cài, cài lại, tệp bị sửa, JSONC, plugin khác, gỡ, không còn tiến trình |

26 test Rust: 4 đơn vị, 15 cho kênh dán tay, 7 cho MCP qua stdio.

## Cần bạn thử

1. `ntl open --chatgpt`, đăng nhập, ghi lại kết quả hoặc lỗi 400.
2. Một vòng MANUAL thật cho mỗi chế độ. Nếu bạn thấy chế độ trên giao diện: `ntl apply --saw-mode think`.
3. Nút Add custom MCP server có xuất hiện không, rồi `ntl doctor --live`.

## Hiệu năng

`scripts/bench.py`, máy đích, repo 3 tệp, 100 lần `ntl status` sau khi cache nóng, MCP rảnh 20 giây.

| Chỉ số | Mục tiêu | `s` + thin LTO + strip | `3`, không LTO, không strip |
| --- | --- | --- | --- |
| status median, ms | – | 2,5 và 4,8 (hai lần đo) | 4,2 |
| status p95, ms | < 200 | 3,7 và 5,7 | 4,7 |
| RSS rảnh, MiB | < 50 | 5,4 | 6,3 |
| CPU rảnh, % | < 1 | 0,0 | 0,0 |
| Binary, MiB | – | 4,84 | 12,2 |

Chênh lệch thời gian giữa các lần đo lớn hơn chênh lệch giữa hai cấu hình, nên chọn bản nhỏ. RSS đỉnh của `status` đo được 14 MiB, có thể gồm bộ nhớ của tiến trình Python trước khi exec. Chưa đo OpenCode, trình duyệt và tunnel-client.
