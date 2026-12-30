# Điểm xuất phát của V3

Commit `2b95c62654b130e8ae97a15b5e9ac33a2f05cbeb`. Đó cũng là HEAD của `main` trên GitHub ngày 2026-12-30. Cây làm việc sạch. Chạy trong một clone riêng.

| Công cụ | Phiên bản |
| --- | --- |
| Hệ điều hành | CaramOS 1.7.0.4, kernel 7.0.0-56, x86_64, 12 luồng, 62 GiB RAM |
| Rust | 1.101.0, toolchain user-local ở `~/.cache/ntl-toolchain` |
| OpenCode | 2.6.7 |
| Bun | 1.4.4, bản nằm trong OpenCode. Không có bun hay node riêng |
| bubblewrap, git | 0.9.0, 2.43.0 |
| tunnel-client | Chưa cài |

`scripts/verify.sh` không đặt `SKIP_OPENCODE`: mã thoát 0 sau 200 giây.

| Phần | Kết quả |
| --- | --- |
| `cargo fmt --check`, `clippy -D warnings`, build release | PASS |
| Test Rust | 26 đạt: 4 unit, 15 manual, 7 MCP stdio |
| Typecheck plugin | PASS |
| `scripts/opencode_test.py`, TUI thật, phản hồi mẫu | 23 kiểm tra đạt. TUI chỉ thử Auto |

## Lỗi tái hiện được ở bản này

| Lỗi | Cách thấy | Kết quả |
| --- | --- | --- |
| `ntl open --chatgpt` dùng API key đã lưu | Khóa giả trong kho đăng nhập OpenCode, provider `openai` trỏ về bẫy localhost, `ntl open --chatgpt -- run -m openai/gpt-5.2 x` | 6 yêu cầu tới bẫy, header mang khóa giả |
| Một `ping` từ client bất kỳ cho ra `highest_mode: WEB_MCP` | Đọc `src/capability.rs` | Điều kiện chỉ xét nonce |
| Phiên này lấy chế độ của phiên khác | Đọc `src/session.rs`, `last_mode` lưu theo dự án | Phiên mới nhận chế độ phiên trước |
| Hủy yêu cầu MCP không dừng test | Đọc `src/mcp.rs`, không dùng `context.ct` | Test chạy tới hết hạn |
