# Nghiệm thu

Chạy lại: `scripts/verify.sh`. Không có ChatGPT trong bất kỳ kiểm tra nào dưới đây. Mức đạt cao nhất: **MANUAL**, với phản hồi mẫu. Bảng 12 mục và bảng theo chế độ: [v3-matrix.md](v3-matrix.md). Kết quả của bản trước: [v3-baseline.md](v3-baseline.md).

| Phần | Kết quả ngày 2026-12-30 |
| --- | --- |
| Test Rust | 41 đạt: 4 unit, 15 manual, 7 MCP stdio, 15 V3 |
| `scripts/opencode_test.py`, TUI OpenCode 2.6.7 thật | Đạt, gồm một phiên Auto và một phiên Think |
| `scripts/tunnel_test.py`, tunnel-client 0.0.23 thật, control plane giả | 16 kiểm tra đạt |
| `cargo +1.89.0 check --locked` | Đạt |
| `actionlint` 1.7.12 | Đạt |
| `scripts/ci-local.sh` | CI chạy trên máy của chủ repo. Commit đã đạt: [ci-local.json](ci-local.json) |
| GitHub Actions | Chưa chạy được: GitHub từ chối khởi động job vì tài khoản bị khóa do thanh toán |

## Kịch bản

| ID | Kết quả | Bằng chứng |
| --- | --- | --- |
| T01 | PASS một phần | Plugin nạp trong profile riêng, provider có sẵn còn nguyên, `/models` trống. Không có hai mục Auto, Think |
| T02 | BLOCKED | Cần ChatGPT |
| T03 | BLOCKED | Cần ChatGPT. Phần cục bộ: đổi Auto, Think, Auto trong một phiên không giữ cờ cũ. Không giả lập lỗi DOM vì dự án không có adapter DOM |
| T04 | PASS với phản hồi mẫu | Cả hai chế độ trong TUI: test đỏ, vá, test xanh, repo gốc không đổi |
| T05 | PASS với phản hồi mẫu | Hỏi tiếp trả về dòng 6 của `calc.py` và kết quả test thật. Dự án khác bị từ chối. Hủy rồi mở lại không ghi lặp |
| T06 | PASS một phần với client giả | Chưa duyệt, thiếu quyền tunnel, tunnel chết giữa lượt, hết hạn, mất Think. Rate limit của ChatGPT không áp dụng vì `ntl` không gửi lượt |
| T07 | PASS trong phạm vi đo | Sáu nguồn khóa giả, 0 yêu cầu qua `ntl open`. Phí thật UNKNOWN. Số liệu: [v3-cost.json](v3-cost.json) |
| T08 | PASS | Cài, cài lại, nâng cấp, tệp bị sửa, JSONC, plugin khác, gỡ, không còn tiến trình |

## Chi phí

Mỗi nguồn được thử ba lần với cùng một provider bẫy trên localhost. Đối chứng dùng `opencode` thường.

| Nguồn khóa giả | Đối chứng | `ntl open` | `ntl open --chatgpt` |
| --- | --- | --- | --- |
| Provider trong config user | có | 0 | 0 |
| Biến môi trường | có | 0 | 0 |
| Kho đăng nhập OpenCode | có | 0 | 0 |
| Config dự án, chạy từ thư mục con | có | 0 | 0 |
| Plugin tự gọi mạng | có | 0 | 0 |
| Dịch vụ nền đang chạy | có | 0 | 0 |

## Hiệu năng

`scripts/bench.py`, máy đích, seed 7, hai bản đo trong cùng một lần chạy. Status 100 lần, tác vụ nhanh 20 lần, test 5 lần, dọn dẹp 1 lần. Số đầy đủ: [v3-bench.json](v3-bench.json).

| Chỉ số | Mục tiêu | 0.1.0 | 0.3.0 |
| --- | --- | --- | --- |
| RSS MCP rảnh, MiB | < 50 | 5,6 | 5,5 |
| RSS đỉnh, 10.000 tệp, MiB | < 50 | 9,6 | 9,7 |
| CPU rảnh, % | < 1 | 0,0 | 0,0 |
| status p95, 3 tệp, ms | < 200 | 15,5 | 7,9 |
| status p95, 10.000 tệp, ms | < 200 | 5,5 | 6,3 |
| Binary, MiB | – | 4,84 | 5,02 |

| Median ở 10.000 tệp, ms | 0.1.0 | 0.3.0 |
| --- | --- | --- |
| Tạo gói | 2401 | 2322 |
| Chạy một test | 1318 | 1139 |
| Tìm chuỗi qua MCP | 2906 | 256 |
| Đọc một tệp qua MCP | 10,3 | 4,0 |
| Liệt kê tệp qua MCP | 10,1 | 9,9 |

- `status` không quét repo, nên không chậm theo số tệp.
- Tìm chuỗi nhanh hơn vì biểu thức nhận diện bí mật không còn rơi vào đường chậm khi gặp chữ có dấu.
- Ở repo 3 tệp, hai lệnh đọc MCP tăng khoảng 1,5 ms (hơn 20%). Đó là hai lần ghi nhỏ cho nhật ký và số lần gọi token. Chấp nhận, vì mỗi lần gọi qua tunnel tốn hơn nhiều.
- Tạo gói và chạy test phần lớn là `git worktree add` và chép tệp vào sandbox.
- Page cache không bị xóa, nên không có số đo cache lạnh thật. Chưa đo OpenCode, trình duyệt và tunnel-client. 50.000 tệp chưa chạy.

## Cần bạn thử

Dùng hai worktree sạch cùng commit, mỗi chế độ một worktree. Kiểm tra trên giao diện rằng bạn đang ở tài khoản Free. Đừng ghi email vào báo cáo.

1. Trong repo thử, `ntl open`, rồi `/ntl --auto` hoặc `/ntl --think` với yêu cầu: “Đọc README và test hiện có. Xác định lỗi trong hàm cộng trong calc.py, chỉ sửa file cài đặt, không thay đổi test.”
2. Dán, gửi, Copy, `/ntl-apply`. Nếu thấy chế độ trên giao diện thì dùng `ntl apply --saw-mode think` thay cho `/ntl-apply`.
3. `/ntl-follow Bạn vừa thay dòng nào và kết quả kiểm thử thực tế là gì?`, rồi `/ntl-apply`.
4. `/ntl-follow Giải thích trường hợp biên của hàm này.`
5. Xem có nút **Add custom MCP server** không. Có thì làm theo [tunnel.vi.md](tunnel.vi.md).

Tạo repo thử: `scripts/fixture.sh /tmp/thử-auto`.
