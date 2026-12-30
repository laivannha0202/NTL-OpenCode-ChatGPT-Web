# Nghiệm thu

Chạy lại: `scripts/verify.sh`. Không có ChatGPT trong bất kỳ kiểm tra nào dưới đây. Mức đã triển khai: **MANUAL** cho cả Auto và Think. Mức đã kiểm chứng với tài khoản thật: **NONE**.

- Trạng thái mười mục, bảng theo chế độ và số đo: [v4-matrix.md](v4-matrix.md)
- Bốn lỗi của V3: [v4-regressions.md](v4-regressions.md)
- Kết quả của bản 0.3.0: [v3-matrix.md](v3-matrix.md), [v3-bench.json](v3-bench.json), [v3-cost.json](v3-cost.json)

## Các mức

| Mức | Nghĩa |
| --- | --- |
| OFFLINE_TEST | Chỉ có fixture hoặc client thử |
| MANUAL | Bạn chuyển gói và câu trả lời bằng clipboard |
| WEB_MCP | Bạn gửi prompt trên chatgpt.com, ChatGPT gọi `ntl` thật |
| FULL_WEB | Chọn trong `/models`, gõ prompt thường, ChatGPT Web Free gọi MCP trong cùng lượt, câu trả lời về đúng phiên OpenCode |

`PLAN_AUTH`, tức `ntl open --chatgpt`, là kênh riêng. Nó không được tính vào mức nào ở trên.

## Đã chạy

| Phần | Kết quả |
| --- | --- |
| Test Rust | 64 đạt: 12 unit, 4 context, 15 manual, 6 MCP stdio, 14 V3, 13 V4 |
| `scripts/opencode_test.py`, TUI OpenCode 2.6.7 thật | 79 kiểm tra đạt: một phiên Auto, một phiên Think, một phiên MCP có `/ntl-status` tự cập nhật, bảy nguồn khóa giả, gỡ khóa |
| `scripts/tunnel_test.py`, tunnel-client 0.0.23 thật, control plane giả | 21 kiểm tra đạt |
| `scripts/live_test_test.py` | Trợ lý thử tay chạy với người dùng giả |
| `scripts/ci-local.sh` | Từ clone sạch. Kết quả nằm ngoài repo, ở `~/.cache/ntl-ci/<sha>` |
| GitHub Actions | Chỉ có run 52711518367 ngày 2026-12-30, hỏng. Chưa chạy lại |

Hai test của 0.3.0 đã được thay: `only_a_fresh_locally_issued_nonce_counts_as_evidence` và `doctor_needs_the_users_word_before_it_claims_web_mcp`. Chúng khẳng định đúng hành vi của lỗi V3-01 và V3-02. Test mới trong `tests/v4.rs` kiểm tra cùng tình huống theo quy tắc mới.

## Chi phí

Mỗi nguồn dùng cùng một provider bẫy trên localhost. Đối chứng là `opencode` thường. Mỗi lần thử qua `ntl` đều xác nhận phiên đã mở thật trước khi tính 0. Số liệu: [v4-cost.json](v4-cost.json).

| Nguồn khóa giả | Đối chứng | `ntl open` | `ntl open --chatgpt` |
| --- | --- | --- | --- |
| Provider trong config user | có | 0 | 0 |
| Biến môi trường | có | 0 | 0 |
| Kho đăng nhập OpenCode | có | 0 | 0 |
| Config dự án, chạy từ thư mục con | có | 0 | 0 |
| Plugin tự gọi mạng | có | 0 | 0 |
| Dịch vụ nền đang chạy | có | 0 | 0 |
| Khóa trong profile `free` của `ntl` | có | 0 | không áp dụng |
| Khóa cạnh OAuth trong profile `chatgpt` | – | không áp dụng | từ chối mở |

Số 0 là số yêu cầu tới bẫy, không phải hóa đơn. Hóa đơn: UNKNOWN.

## Hiệu năng

`scripts/bench.py`, máy đích, seed 7, hai bản đo trong cùng một lần chạy. Status 100 lần, tác vụ nhanh 20 lần, test 5 lần, dọn dẹp 1 lần. Bảng số: [v4-matrix.md](v4-matrix.md#số-đo). Số đầy đủ: [v4-bench.json](v4-bench.json).

- Tạo gói và chạy test nhanh hơn vì checkout và chép tệp vào sandbox chạy song song. Không có cache nào tham gia.
- Hỏi tiếp nhanh hơn vì index của worktree được làm mới một lần. Trước đó Git băm lại mọi tệp ở mỗi lần `diff`, tùy lúc tạo.
- Page cache không bị xóa, nên không có số đo cache lạnh. Chưa đo OpenCode, trình duyệt và tunnel-client.
- Trên repo 3 tệp, chênh lệch giữa hai bản nằm trong nhiễu.

## Cần bạn thử

Kiểm tra trên giao diện rằng bạn đang ở tài khoản Free. Đừng ghi email vào báo cáo.

1. `scripts/live_test.py`: bảy lượt trên chatgpt.com, xem Auto và Think có chạy trên tài khoản của bạn.
2. Hai repo thử, mỗi chế độ một repo: `scripts/fixture.sh /tmp/thử-auto`. Trong đó `ntl init --test 'unit=python3 -m unittest discover -s tests'`, `ntl open`, rồi `/ntl --auto` hoặc `/ntl --think` với yêu cầu: “Đọc README và test, tái hiện lỗi hàm cộng trong calc.py, chỉ sửa hàm đó, chạy lại toàn bộ test đã cho, báo diff và kết quả từng lệnh. Không sửa test.”
3. `/ntl-follow Bạn sửa tệp nào, dòng nào, và test chạy bằng lệnh gì?`, rồi `/ntl-follow Giải thích trường hợp biên của hàm này.`
4. chatgpt.com/plugins, bấm **+**. Có **Add custom MCP server** thì làm theo [tunnel.vi.md](tunnel.vi.md).
