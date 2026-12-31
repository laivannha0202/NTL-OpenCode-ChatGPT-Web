# Ma trận V5

Bản mới hơn: [v5-1-matrix.md](v5-1-matrix.md). Trạng thái ngày 2026-12-31. PASS, PARTIAL, BLOCKED, FAIL, NOT_RUN. Không cộng điểm giữa các dòng.

## Từng chế độ

| Mức | Auto | Think | Bằng chứng |
| --- | --- | --- | --- |
| OFFLINE_TEST | PASS | PARTIAL | `scripts/web_test.py` chạy trọn với Auto. Với Think, `tests/v5.rs` mới thử phần Rust, chưa chạy qua TUI |
| BROWSER_READY | PASS | PASS | Brave 159 mở thật với profile riêng. Đăng nhập Free: người dùng xác nhận |
| MANUAL_REAL | NOT_RUN | NOT_RUN | Dán tay không cần tunnel, chưa có ai chạy |
| WEB_MCP_REAL | BLOCKED | BLOCKED | Chưa có tunnel đang chạy |
| CHAT_ONLY_REAL | BLOCKED | BLOCKED | Như trên |
| FULL_WEB_REAL | BLOCKED | BLOCKED | Như trên |
| Có trong `/models` thật | Không | Không | Chưa có lượt thật nào |

PLAN_AUTH (`ntl open --chatgpt`) là đường khác, không chạy ở V5 và không tính vào bảng này.

## Điều kiện của tài khoản

| Điều kiện | Trạng thái | Ai xác nhận |
| --- | --- | --- |
| Đăng nhập gói Free cá nhân | USER_CONFIRMED | Người dùng |
| Add custom MCP server | Có | Người dùng |
| Connection, Tunnel | Có | Người dùng |
| Nút Think trong ô nhập | Có | Người dùng |
| Tạo tunnel và khóa trên Platform | Người dùng báo đã tạo | Khóa đã bị dán vào chat nên phải thay. `ntl` không dùng khóa đó |
| Khóa chỉ có quyền Tunnels | Chưa rõ | – |
| Tunnel nối được tới OpenAI | NOT_RUN | – |

## Ca thử thật

| Ca | Trạng thái | Cần gì |
| --- | --- | --- |
| L1 mở lại profile, còn đăng nhập | PARTIAL | Đã mở lại thật. Chờ người dùng xác nhận còn đăng nhập |
| L2 Auto trả chuỗi ngẫu nhiên | BLOCKED | Khóa tunnel mới |
| L3 Think với chuỗi khác | BLOCKED | Như trên |
| L4 hỏi tiếp cùng đoạn chat | BLOCKED | Như trên |
| L5 MCP ping và đọc tệp mồi | BLOCKED | Như trên |
| L6 lỗi, vá, test, diff | BLOCKED | Như trên |
| L7 hủy giữa chừng | BLOCKED | Như trên |
| L8 hai phiên, khởi động lại | BLOCKED | Như trên |

Số lượt ChatGPT thật đã dùng: 0.

## Kiểm thử tự động

| Bộ | Số kiểm tra | Phạm vi |
| --- | --- | --- |
| `cargo test` | 74 | 64 của V4 giữ nguyên, 10 mới cho trình duyệt, relay, cầu nối, tunnel |
| `scripts/web_test.py` | 57 | OpenCode thật, thẻ trong trình duyệt thật, host giả: gửi, nhận, vá, hỏi tiếp, từ chối, hủy, hai dự án |
| `scripts/opencode_test.py` | 89 | TUI, dán tay, 8 nguồn khóa bẫy ở ba cách mở. Bẫy nhận 0 yêu cầu |
| `scripts/tunnel_test.py` | 34 | tunnel-client thật, control plane giả, khóa giả |
| `scripts/browser_test.py` | 11 | Trình duyệt thật không hiện cửa sổ, trang đăng nhập giả |

Trang giả không chứng minh gì về giao diện ChatGPT. Mọi lượt trong các bộ này mang nhãn mock và không đưa chế độ nào vào `/models`.

## Hiệu năng

i9-8950HK. Lúc rảnh đo 15 giây, thẻ đang mở, máy chủ thử ở cùng máy. RAM là PSS của cả nhóm tiến trình.

| Thành phần | RAM, MiB | CPU, % một lõi | Khởi động, giây |
| --- | --- | --- | --- |
| `ntl web-host` | 3,1 | 0 | – |
| `ntl mcp serve --web` | 3,7 | 0,13 | – |
| tunnel-client | 29,7 | 0,53 | 0,33 |
| Trình duyệt không hiện cửa sổ, một trang | 169,3 | 5,33 | 0,66 |
| OpenCode 2.6.7 | 415,6 | 10 | 2,81 |

Trang của host giả hỏi máy chủ thử 5 lần mỗi giây, nên CPU của trình duyệt cao hơn thực tế. Mục tiêu cho phần Rust đều đạt: dưới 50 MiB, dưới 1% CPU, `status` p95 dưới 200 ms.

Trung vị, mili giây, so với V4 trên repo sinh tự động. Số đủ ở [v5-bench.json](v5-bench.json).

| Việc | V4, 10k tệp | V5, 10k tệp | V4, 50k tệp | V5, 50k tệp |
| --- | --- | --- | --- | --- |
| `pack` | 1195 | 1204 | 4552 | 4824 |
| `status` | 7,7 | 5,1 | 4,1 | 7,9 |
| `follow` | 34 | 26 | 58 | 102 |
| Vá và test | 650 | 606 | 2684 | 2784 |
| MCP `search_text` | 215 | 213 | 1079 | 1074 |

V5 không nhanh hơn V4. Ở 50k tệp, `follow` chậm hơn trong lần đo này, p95 407 ms so với 96 ms. Chưa tìm nguyên nhân, có thể do nhiễu. Không có cache nào được thêm.

## Lỗi được bài thử V5 tìm ra và đã sửa

| Lỗi | Hậu quả nếu bỏ qua |
| --- | --- |
| Thẻ chờ dài làm nghẽn tunnel-client | Mỗi tool của ChatGPT chậm tới 25 giây |
| `/compact` bị coi là yêu cầu của người dùng | Tốn một tin nhắn Free và lẫn vào đoạn chat |
| `opencode run` không hiện mã mở thẻ | Chờ 25 phút rồi mới báo hết hạn |
| Lỗi trong luồng SSE khiến OpenCode gửi lại | Có thể gửi trùng yêu cầu |

## Chưa giải quyết

- Chưa biết ChatGPT có nhận `ui/message` tự động, có giữ Think cho các tin đó, và có giữ thẻ sống lâu không. Xem [v5-transport.md](v5-transport.md).
- `ntl` không đọc được chế độ thật và thông báo hết hạn mức. Cả hai do người dùng nhìn.
- `ntl` không dừng được việc sinh chữ của ChatGPT khi bạn hủy. Tool và câu trả lời của lượt đó bị từ chối.
- Mỗi dự án chỉ có một task hoạt động. Hai phiên cùng một dự án không chạy song song được.
- Tệp lớn hơn 48 KiB được ChatGPT đọc từng đoạn. Yêu cầu tối đa 16 KiB, câu trả lời tối đa 256 KiB.
