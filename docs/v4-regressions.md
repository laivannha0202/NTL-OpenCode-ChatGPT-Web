# Bốn lỗi của V3

Sinh từ `docs/v4-report.json` bằng `scripts/check_report_v4.py --write`. Đừng sửa tay.

Bốn lỗi nằm trong mười mục V4, không phải mục riêng. Test đỏ được chạy trên `11499c03d219` trước khi sửa.

| Lỗi | Mục | Trạng thái | Nhận định | Thấy gì ở bản cũ |
| --- | --- | --- | --- | --- |
| V3-01 | P0-04 | **FIXED** | Doctor gom công cụ từ nhiều task | Bốn task, mỗi task một công cụ, cộng một ping: highest_mode là WEB_MCP |
| V3-02 | P0-05 | **FIXED** | Xác nhận Free không hết hạn | `confirmed_at` và `attested_at` bằng 1: highest_mode vẫn là WEB_MCP |
| V3-03 | P0-06 | **FIXED** | Danh sách đăng nhập lạ bị coi là chưa đăng nhập | null, {}, [1], thiếu connections, connections null, nhà cung cấp khác, danh sách bọc trong data: cả bảy đều mở phiên |
| V3-04 | P0-06 | **FIXED** | Lệnh gỡ API key bị chính guard chặn | Chạy đúng lệnh trong thông báo lỗi, `ntl open --chatgpt -- auth logout`, lại nhận cùng thông báo đó |

## V3-01

Nguyên nhân: `capability.rs` `called_tools` đọc nhật ký của mọi task WebMcp trong dự án rồi hợp lại.

Sửa: Bỏ `called_tools`. Mỗi prompt MCP có một lượt riêng trong `run.json`, gắn với task, workspace, thế hệ, kết nối và thời hạn. `evidence.rs` chỉ tính bước đúng thứ tự.

Test giữ lại: `mixed_tasks_cannot_prove_web_mcp`, `steps_count_only_in_causal_order_and_on_the_same_tree`.

## V3-02

Nguyên nhân: Chỉ mã ping có hạn. Hai mốc xác nhận chỉ được kiểm tra có hay không.

Sửa: Xác nhận gắn với mã bằng chứng người dùng vừa xem và hết hạn cùng lượt. Kiểm tra giờ ở lúc nhận ping, lúc xác nhận và lúc đọc. Đồng hồ lùi thì từ chối.

Test giữ lại: `evidence_and_attestation_end_with_the_run`, `a_run_ends_exactly_at_its_deadline_and_distrusts_the_clock`, `records_of_0_3_and_damaged_ones_have_to_be_verified_again`.

## V3-03

Nguyên nhân: `as_array().into_iter().flatten()` biến mọi kiểu không phải mảng thành danh sách rỗng.

Sửa: `auth.rs` đọc theo kiểu, điều không nhận ra là lỗi. Hỏi OpenCode không kèm policy, vì policy làm nó giấu đăng nhập. Mọi câu hỏi chạy không mạng, có hạn giờ và hạn cỡ.

Test giữ lại: `only_an_empty_list_or_one_openai_oauth_passes`, `a_sign_in_ntl_cannot_read_never_reaches_a_session`.

## V3-04

Nguyên nhân: `Guard::verify` chạy trước mọi lệnh chuyển cho OpenCode, kể cả logout.

Sửa: `ntl auth status` và `ntl auth logout --profile` là đường riêng với tham số cố định, chỉ gỡ một đăng nhập của profile ntl. Thông báo, README và help đổi theo.

Test giữ lại: `a_refused_profile_can_be_repaired_without_touching_the_others`.
