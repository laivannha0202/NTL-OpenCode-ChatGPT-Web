# Trạng thái 10 mục V4

Sinh từ `docs/v4-report.json` bằng `scripts/check_report_v4.py --write`. Đừng sửa tay.

Đo ngày 2026-12-30, trên CaramOS 1.7.0.4 x86_64, i9-8950HK, OpenCode 2.6.7, tunnel-client 0.0.23, Rust 1.101.0. Nền: `11499c03d219`. Mã được đo: `01fc9568665d`.

Tổng: 3 PASS, 5 PARTIAL, 2 BLOCKED, 0 FAIL, 0 UNKNOWN = 10.

| Mục | Nội dung | Trước | Kết quả | Bằng chứng | Trạng thái | Vướng | Việc tiếp |
| --- | --- | --- | --- | --- | --- | --- | --- |
| P0-01 | Hợp đồng suy luận | V3 ghi không tìm thấy giao diện nào | Có hai hướng chính thức cần thử. Không có lượt nào đi và về từ OpenCode | static | **BLOCKED** | Cả hai hướng cần tài khoản có Add custom MCP server | Bạn mở chatgpt.com/plugins, bấm +, xem có mục đó không |
| P0-02 | Kiểm thử tài khoản Free | Chưa có quy trình riêng | Trợ lý bảy lượt chạy với người dùng giả. Chưa có lượt thật nào | mock | **BLOCKED** | Cần tài khoản ChatGPT Free của bạn | Bạn chạy scripts/live_test.py một lần |
| P0-03 | MCP và tunnel | Đủ bước với client giả, nhưng probe và doctor dùng hai loại mã khác nhau | tunnel-client 0.0.23 thật, control plane giả: đọc mồi, đỏ, vá, xanh, diff trong một lượt, doctor xét đúng lượt đó | local_integration, mock | **PARTIAL** | Cần tunnel, runtime key và quyền custom MCP của bạn | Làm theo docs/tunnel.vi.md trên repo mồi |
| P0-04 | Không gom bằng chứng MCP | Bốn task rời rạc cho ra WEB_MCP | Chỉ một lượt đủ chuỗi, đúng thứ tự, một kết nối mới được tính. Client thử luôn mang nhãn mock | unit, local_integration, mock | **PASS** | – | – |
| P0-05 | Hạn và thu hồi xác nhận | Xác nhận từ năm 1970 vẫn cho ra WEB_MCP | Hạn 30 phút tính từ lúc phát prompt, không gia hạn. TTL−1 còn, TTL và TTL+1 hết. Bản ghi V3 phải xác minh lại | unit, local_integration | **PASS** | – | – |
| P0-06 | Loại đăng nhập, khôi phục, ntl cost | Danh sách đăng nhập lạ vẫn mở phiên. Lệnh gỡ khóa bị chặn | Bảy nguồn khóa giả: đối chứng đều có yêu cầu, qua ntl là 0. Gỡ khóa chạy với OpenCode thật. Hóa đơn UNKNOWN | unit, local_integration | **PASS** | – | – |
| P1-01 | Provider và chọn mode | /models trống, /ntl-modes chỉ nói không có | /ntl-modes tách ba chiều, có lý do, lần kiểm tra và lệnh tiếp. /models không có mục giả | local_integration | **PARTIAL** | P0-01 | Viết provider sau khi một hướng của P0-01 đi và về được |
| P1-02 | Streaming, hủy, hỏi tiếp | Hủy và hỏi tiếp đạt với phản hồi mẫu. /ntl-status đứng yên | /ntl-status tự cập nhật từng bước, ghi là local_progress. model_stream=false | local_integration, mock | **PARTIAL** | Không có nguồn stream, chưa có hội thoại thật. Compaction của OpenCode chưa thử vì profile không có model | Làm cùng P0-01 |
| P1-03 | Context | Chỉ hiểu tên tệp. Tệp dài gửi nguyên hoặc báo quá cỡ | Tìm đủ tệp theo đáp án, 0 tệp thừa trên repo đo. Nhanh hơn V3 ở repo lớn, xem Số đo | unit, local_integration | **PARTIAL** | Không làm cache chỉ mục: lý do ở docs/architecture.md. Tệp trên 512 KiB vẫn bị từ chối. Import chỉ hiểu Rust, TypeScript, JavaScript, Python | Thêm cache khi có số đo cho thấy bước tìm là phần chậm |
| P1-04 | CI, gói, tài liệu | CI local ghi kết quả vào repo, làm bẩn cây mã | CI local đạt từ clone sạch. Gói: cài, nâng từ 0.3.0, làm tiếp task cũ, quay lại, gỡ. GitHub Actions vẫn chỉ có một lần chạy hỏng 52711518367 | local_integration, static | **PARTIAL** | Chưa chạy trên GitHub, chưa phát hành | Bạn quyết định push, bấm chạy workflow CI và tạo tag v0.4.0 |

## Chẩn đoán, thay đổi, kiểm tra

### P0-01

Ba fork đều đi qua trình duyệt. Tài liệu OpenAI có `ui/message` của MCP App và MCP Events, đều làm ChatGPT chạy lượt mới, nhưng chưa thử được và không có trường chọn Auto hay Think.

- Thay đổi: `docs/v4-transport.md`, `src/modes.rs dimensions`
- Test: không
- Lệnh: chưa chạy được

### P0-02

Thiếu công cụ ghi kết quả thử tay mà không lẫn mock với thật.

- Thay đổi: `scripts/live_test.py`, `scripts/live_test_test.py`
- Test: `scripts/live_test_test.py`
- Lệnh: `python3 scripts/live_test_test.py` → 0

### P0-03

Prompt của `ntl probe` bảo gọi `ping` với mã tùy ý, còn doctor chỉ nhận mã do nó phát, nên một lượt mồi không bao giờ thành bằng chứng.

- Thay đổi: `src/evidence.rs issue, ping, record`, `src/probe.rs check, revoke`, `src/context.rs mcp_prompt`, `scripts/tunnel_test.py whole_chain`
- Test: `the_probe_tells_a_reader_of_the_bait_from_a_guess`, `full_cycle_with_automatic_write_policy`
- Lệnh: `python3 scripts/tunnel_test.py target/release/ntl` → 0; `cargo test --locked --test mcp` → 0

### P0-04

`called_tools` gộp mọi lần gọi OK của mọi task trong dự án.

- Thay đổi: `src/evidence.rs`, `src/capability.rs doctor`, `src/mcp.rs dispatch`
- Test: `mixed_tasks_cannot_prove_web_mcp`, `one_whole_run_counts_once_the_user_vouches_for_exactly_that_evidence`, `a_test_client_stays_a_mock_even_when_attested`, `steps_count_only_in_causal_order_and_on_the_same_tree`, `two_servers_racing_for_one_nonce_leave_one_owner`, `several_open_runs_need_a_name`
- Lệnh: `cargo test --locked --test v4` → 0; `cargo test --locked --bin ntl` → 0

### P0-05

`confirmed_at` và `attested_at` chỉ được kiểm tra bằng is_some.

- Thay đổi: `src/evidence.rs invalid, attest, account_changed`, `src/util.rs now_ms`
- Test: `evidence_and_attestation_end_with_the_run`, `a_nonce_is_refused_late_twice_and_elsewhere`, `a_run_ends_exactly_at_its_deadline_and_distrusts_the_clock`, `an_attestation_covers_only_what_was_shown`, `records_of_0_3_and_damaged_ones_have_to_be_verified_again`, `signing_out_ends_open_runs`
- Lệnh: `cargo test --locked --test v4` → 0; `cargo test --locked --bin ntl` → 0

### P0-06

Bộ đọc bỏ qua mọi thứ không phải mảng. Ngoài review: OpenCode giấu đăng nhập mà policy cấm kết nối, nên khóa Anthropic trong profile ChatGPT không bị thấy.

- Thay đổi: `src/auth.rs parse, chatgpt_only`, `src/guard.rs Guard, Attempt, auth_logout`, `scripts/opencode_test.py cost_guard`
- Test: `only_an_empty_list_or_one_openai_oauth_passes`, `a_sign_in_ntl_cannot_read_never_reaches_a_session`, `a_refused_profile_can_be_repaired_without_touching_the_others`, `the_plan_route_needs_the_users_word_about_credits`, `cost_reports_the_attempt_that_really_happened_last`
- Lệnh: `cargo test --locked --test v4` → 0; `cargo test --locked --bin ntl` → 0; `python3 scripts/opencode_test.py target/release/ntl` → 0

### P1-01

Không có nguồn suy luận để đăng ký. OpenCode không thiếu API: provider đăng ký được từ plugin.

- Thay đổi: `src/modes.rs dimensions`, `plugin/ntl-web/tui.tsx showModes`
- Test: `scripts/opencode_test.py`
- Lệnh: `scripts/typecheck-plugin.sh` → 0; `python3 scripts/opencode_test.py target/release/ntl` → 0

### P1-02

Không có stream model. Tiến độ của Rust có sẵn nhưng OpenCode không hiện.

- Thay đổi: `src/session.rs status, more`, `plugin/ntl-web/tui.tsx show`
- Test: `cancelling_a_request_stops_its_test_but_not_the_task`, `the_wire_survives_split_characters_joined_and_broken_frames`, `a_follow_up_answers_from_evidence_and_can_change_code_again`, `a_task_keeps_its_commit_when_the_branch_changes_under_it`, `plugin_rpc_checks_version_deadline_session_and_replays`
- Lệnh: `cargo test --locked` → 0; `python3 scripts/opencode_test.py target/release/ntl` → 0

### P1-03

Gói chậm chủ yếu do checkout và chép tệp tuần tự. Checkout song song làm index bị nghi là đã đổi, nên `git diff` chậm theo, và đã được làm mới một lần.

- Thay đổi: `src/select.rs`, `src/context.rs export, ranges`, `src/session.rs preview, refresh_index`, `scripts/bench.py`
- Test: `the_choice_matches_the_known_answers_and_says_why`, `a_long_file_is_sent_in_part_can_be_extended_and_still_patched`, `a_secret_is_refused_when_named_and_left_out_when_found`, `imports_resolve_to_repository_paths`, `test_files_match_on_word_boundaries`, `a_window_keeps_whole_lines_around_the_focus`
- Lệnh: `cargo test --locked --test context` → 0; `scripts/bench.py --baseline` → 0

### P1-04

Kết quả nằm trong tệp được theo dõi, nên mỗi lần chạy cần thêm một commit.

- Thay đổi: `scripts/ci-local.sh`, `scripts/package_test.sh`, `scripts/check_report_v4.py`, `README.vi.md`, `README.md`
- Test: `scripts/check_report_v4.py`
- Lệnh: `scripts/ci-local.sh` → 0

## Theo chế độ

| | Auto | Think |
| --- | --- | --- |
| **Mức đã triển khai** | MANUAL | MANUAL |
| **Mức đã kiểm chứng với tài khoản thật** | NONE | NONE |
| Tên hiển thị | GPT Web Free Auto | GPT Web Free Think |
| Có trong /models | Không | Không |
| Provider | không đăng ký, xem P0-01 | không đăng ký, xem P0-01 |
| Điểm khởi tạo | /ntl trong OpenCode, rồi người dùng gửi trên chatgpt.com | /ntl trong OpenCode, rồi người dùng gửi trên chatgpt.com |
| Cách chọn chế độ | người dùng tự chọn trên chatgpt.com | người dùng tự chọn trên chatgpt.com |
| Tín hiệu xác nhận | không có. Chỉ user_observed | không có. Chỉ user_observed |
| Tài khoản | chưa thử tài khoản nào | chưa thử tài khoản nào |
| Đầu ra thật | Không | Không |
| Streaming | Không | Không |
| MCP đọc | client thử | client thử |
| MCP ghi | client thử | client thử |
| MCP test | client thử | client thử |
| Diff | TUI thật, phản hồi mẫu | TUI thật, phản hồi mẫu |
| Hỏi tiếp | TUI thật, phản hồi mẫu | TUI thật, phản hồi mẫu |
| Hủy | task, test và lần gọi MCP. Không hủy được lượt của ChatGPT | task, test và lần gọi MCP. Không hủy được lượt của ChatGPT |
| Lần xác nhận quyền | chưa có | chưa có |
| Thao tác tay lượt đầu | 5: /ntl, dán, gửi, Copy, /ntl-apply. Lần đầu mỗi dự án thêm --yes | 5: /ntl, dán, gửi, Copy, /ntl-apply. Lần đầu mỗi dự án thêm --yes |
| Thao tác tay mỗi lượt sau | 4 khi test còn đỏ: dán, gửi, Copy, /ntl-apply. 5 khi hỏi tiếp, thêm /ntl-follow | 4 khi test còn đỏ: dán, gửi, Copy, /ntl-apply. 5 khi hỏi tiếp, thêm /ntl-follow |
| Nguồn chi phí | gói ChatGPT của bạn, khi bạn tự gửi | gói ChatGPT của bạn, khi bạn tự gửi |
| Phí đã xác minh | UNKNOWN | UNKNOWN |
| OpenCode mở lượt | Không (chưa có đường đã kiểm chứng) | Không (chưa có đường đã kiểm chứng) |
| ChatGPT gọi MCP trong cùng lượt | UNKNOWN (đủ chuỗi với client thử) | UNKNOWN (đủ chuỗi với client thử) |
| Câu trả lời về đúng phiên | Không (chỉ phản hồi mẫu qua clipboard) | Không (chỉ phản hồi mẫu qua clipboard) |

## Số đo

| Chỉ số | Giá trị | Nguồn |
| --- | --- | --- |
| tạo gói, 10000 tệp, 0.3.0, p95 ms | 2176.47 | `docs/v4-bench.json` |
| tạo gói, 10000 tệp, 0.4.0, p95 ms | 1615.57 | `docs/v4-bench.json` |
| tạo gói theo --file, 10000 tệp, 0.3.0, p95 ms | 2231.5 | `docs/v4-bench.json` |
| tạo gói theo --file, 10000 tệp, 0.4.0, p95 ms | 1519.94 | `docs/v4-bench.json` |
| hỏi tiếp, 10000 tệp, 0.3.0, p95 ms | 326.85 | `docs/v4-bench.json` |
| hỏi tiếp, 10000 tệp, 0.4.0, p95 ms | 39.01 | `docs/v4-bench.json` |
| chạy một test, 10000 tệp, 0.3.0, p95 ms | 1256.37 | `docs/v4-bench.json` |
| chạy một test, 10000 tệp, 0.4.0, p95 ms | 859.76 | `docs/v4-bench.json` |
| tạo gói, 50000 tệp, 0.3.0, p95 ms | 9250.44 | `docs/v4-bench.json` |
| tạo gói, 50000 tệp, 0.4.0, p95 ms | 5478.12 | `docs/v4-bench.json` |
| tạo gói theo --file, 50000 tệp, 0.3.0, p95 ms | 8815.1 | `docs/v4-bench.json` |
| tạo gói theo --file, 50000 tệp, 0.4.0, p95 ms | 5415.4 | `docs/v4-bench.json` |
| hỏi tiếp, 50000 tệp, 0.3.0, p95 ms | 235.44 | `docs/v4-bench.json` |
| hỏi tiếp, 50000 tệp, 0.4.0, p95 ms | 159.63 | `docs/v4-bench.json` |
| chạy một test, 50000 tệp, 0.3.0, p95 ms | 4940.38 | `docs/v4-bench.json` |
| chạy một test, 50000 tệp, 0.4.0, p95 ms | 3346.33 | `docs/v4-bench.json` |
| status nóng, 10000 tệp, 0.3.0, p95 ms | 8.27 | `docs/v4-bench.json` |
| RSS đỉnh khi tạo gói, 10000 tệp, 0.3.0, MiB | 10.9 | `docs/v4-bench.json` |
| RSS MCP rảnh, 10000 tệp, 0.3.0, MiB | 5.5 | `docs/v4-bench.json` |
| CPU MCP rảnh, 10000 tệp, 0.3.0, % | 0.0 | `docs/v4-bench.json` |
| binary, 0.3.0, MiB | 5.02 | `docs/v4-bench.json` |
| status nóng, 10000 tệp, 0.4.0, p95 ms | 6.63 | `docs/v4-bench.json` |
| RSS đỉnh khi tạo gói, 10000 tệp, 0.4.0, MiB | 9.2 | `docs/v4-bench.json` |
| RSS MCP rảnh, 10000 tệp, 0.4.0, MiB | 5.7 | `docs/v4-bench.json` |
| CPU MCP rảnh, 10000 tệp, 0.4.0, % | 0.0 | `docs/v4-bench.json` |
| binary, 0.4.0, MiB | 5.34 | `docs/v4-bench.json` |
| tệp cần tìm theo tên hàm | 2 | `docs/v4-bench.json` |
| tệp tìm đúng theo tên hàm | 2 | `docs/v4-bench.json` |
| tệp thừa theo tên hàm | 0 | `docs/v4-bench.json` |
| yêu cầu tới bẫy qua ntl open strict | 0 | `docs/v4-cost.json` |
