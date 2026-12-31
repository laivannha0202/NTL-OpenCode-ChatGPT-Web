# Ma trận V5.1

Sinh từ `docs/v5-1-report.json` bằng `scripts/check_report_v51.py --write`. Đừng sửa tay.

Ngày 2026-12-31, trên CaramOS 1.7 x86_64, i9-8950HK, OpenCode 2.7.0, Brave 159, tunnel-client 0.0.23.

## Từng chế độ

| Mức | Auto | Think |
| --- | --- | --- |
| OFFLINE_TEST | PASS | PASS |
| BROWSER_READY | PASS | PASS |
| MANUAL_REAL | NOT_RUN | NOT_RUN |
| WEB_MCP_REAL | BLOCKED | BLOCKED |
| CHAT_ONLY_REAL | BLOCKED | BLOCKED |
| FULL_WEB_REAL | BLOCKED | BLOCKED |
| Ai xác nhận chế độ | MODE_UNVERIFIED | MODE_UNVERIFIED |
| Lượt ChatGPT thật | 0 | 0 |
| Số lần bấm để gửi mỗi lượt | chưa đo | chưa đo |
| Số lần duyệt quyền mỗi lượt | chưa đo | chưa đo |

Host giả không chứng minh gì về ChatGPT. Mức có chữ REAL chỉ tính lượt thật.

## Ca thử thật

| Ca | Auto | Think |
| --- | --- | --- |
| L0 mở lại profile, còn đăng nhập | PARTIAL | PARTIAL |
| L1 ping và đọc tệp mồi qua plugin | BLOCKED | BLOCKED |
| L2 gửi từ OpenCode, nhận về đúng phiên | BLOCKED | BLOCKED |
| L3 hỏi tiếp cùng hội thoại | BLOCKED | BLOCKED |
| L4 test đỏ, vá, test xanh, diff | BLOCKED | BLOCKED |
| L5 mở bình thường, chọn trong /models | BLOCKED | BLOCKED |
| L6 hủy và hai phiên với lượt thật | BLOCKED | BLOCKED |
| L7 không fallback, không lộ bí mật, dọn dẹp | PARTIAL | PARTIAL |

## Từng mục

### P0-01 Lượt Free thật đi và về: BLOCKED

- Hiện tượng: Chưa có lượt nào với ChatGPT thật.
- Nguyên nhân: Plugin ntl chưa được tạo ở chatgpt.com/plugins. Chỉ chủ tài khoản đồng ý được cảnh báo ở đó.
- Đã sửa: `scripts/live_web.py`: preflight, L1 đến L5, tiếp tục từ ca dở, lọc bằng chứng.
- Kiểm thử: `scripts/live_web_test.py`
- Bằng chứng (local_integration): Preflight thật đạt cả 6 điều kiện. Số lượt thật: 0.
- Còn thiếu: Tạo và cài plugin, rồi chạy `live_web.py run` cho từng chế độ.

### P0-02 Tự gửi qua MCP App: PARTIAL

- Hiện tượng: Thẻ coi mọi lỗi là bị từ chối và cho gửi lại, nên mất mạng có thể gửi trùng. Bấm Gửi mà lại bị từ chối thì thẻ treo.
- Nguyên nhân: `deliver` trong `relay.html` không phân biệt host trả lỗi với host im lặng.
- Đã sửa: `relay.html`, `TurnState`, `next`, `sent`, `started` trong `relay.rs`: ACCEPTED, STARTED, USER_ACTION_REQUIRED và DELIVERY_UNKNOWN tách riêng. Tin không rõ số phận không được gửi lại.
- Kiểm thử: `what_the_chat_did_with_a_request_is_never_guessed`, `web_test.py`: từ chối hai lần, tải lại thẻ giữa lúc gửi, hai yêu cầu liên tiếp
- Bằng chứng (mock): Với host giả, yêu cầu thứ hai không cần bấm hay dán. ChatGPT thật có cho `ui/message` tự động không: chưa biết.
- Còn thiếu: Lượt thật để đếm số lần bấm. Help Center ghi việc chọn plugin chỉ có hiệu lực cho một tin, nên tin do thẻ gửi có thể không gọi được `submit_reply`.

### P0-03 Tính đúng đắn của Auto và Think: PARTIAL

- Hiện tượng: Lượt mới dùng lại lời xác nhận cũ, và lời xác nhận không bao giờ hết hạn. Xóa profile trình duyệt không xóa bằng chứng.
- Nguyên nhân: `prove` ghi `answered_at` của lượt mới cạnh `seen` của lượt cũ. `verified` không đọc thời gian.
- Đã sửa: `Round`, `Confirmed`, `why_not` trong `relay.rs`: xác nhận gắn với một lượt, phiên, thẻ, hội thoại, người dùng ẩn danh. Hạn 7 ngày. `browser.rs`, `tunnel.rs` đổi epoch khi đăng xuất, xóa profile, đổi tunnel.
- Kiểm thử: `a_confirmation_belongs_to_one_turn_and_does_not_outlive_it`, `another_account_starts_from_nothing_however_ntl_learns_of_it`, `an_answer_counts_only_from_the_chat_that_has_the_card`
- Bằng chứng (unit, mock, static): Tài liệu công khai có `openai/session` và `openai/subject`, không có trường nào cho chế độ.
- Còn thiếu: Không có cách công khai để đọc hay đổi chế độ. Tốt nhất là MODE_USER_CONFIRMED. Chọn trong /models chỉ định tuyến tới đoạn chat đã ghép.

### P0-04 Secure MCP Tunnel và plugin thật: PARTIAL

- Hiện tượng: Chưa có tunnel chạy. `ntl tunnel start` báo sẵn sàng cả khi OpenAI từ chối khóa.
- Nguyên nhân: `/readyz` của tunnel-client vẫn là 200 khi mọi câu trả lời là 403. Hai khóa dán dính liền cũng được lưu.
- Đã sửa: `answers`, `refusal`, `polled_at` trong `tunnel.rs`. `scripts/nhap-khoa.sh`.
- Kiểm thử: `tunnel_test.py`: hai khóa dính liền, khóa bị 403
- Bằng chứng (live_platform, mock): Khóa mới được OpenAI nhận: GET tunnel trả 200, poll trả 204. Chưa có lệnh nào từ ChatGPT.
- Còn thiếu: Tạo và cài plugin. ChatGPT gọi ping và đọc tệp mồi.

### P1-01 Think ngang mức kiểm thử của Auto: PASS

- Hiện tượng: Chỉ Auto chạy qua TUI. Sau khi chọn model, OpenCode hiện bảng low, medium, high dễ nhầm với Think.
- Nguyên nhân: `web_test.py` cố định Auto và chưa từng chọn model trong /models. Provider không khai `variants`.
- Đã sửa: `web_test.py` nhận chế độ, mỗi chế độ một HOME và repo. `provider` trong `web_host.rs`.
- Kiểm thử: `web_test.py` auto và think, cùng một bộ kiểm tra, gồm chọn trong /models ở tiến trình mới
- Bằng chứng (mock): Hai chế độ đạt cùng số kiểm tra trên OpenCode 2.7.0.
- Còn thiếu: không

### P1-02 Hủy xuyên suốt: PARTIAL

- Hiện tượng: Hủy trúng lúc ghi bản vá bị bỏ qua. Thoát OpenCode giữa lượt để lại lượt và test đang chạy. Lượt mới đi vào đoạn chat còn bận.
- Nguyên nhân: `commit` và `run_tests` xóa cờ hủy của người khác. `web-host` thoát mà không hủy lượt đang chờ.
- Đã sửa: `cancel`, `finish_cancel`, `locked` trong `session.rs`. `hold`, `orphan`, `stopping` trong `relay.rs`. `run`, `stop` trong `web_host.rs`.
- Kiểm thử: `a_cancellation_that_met_a_write_is_carried_out_by_whoever_comes_next`, `a_chat_that_may_still_be_writing_gets_nothing_new`, `web_test.py`: Esc, thoát giữa lượt, chờ người dùng báo đã dừng
- Bằng chứng (unit, mock): Test dừng, không còn tiến trình mồ côi, câu trả lời muộn bị từ chối, bản vá đã áp dụng còn nguyên.
- Còn thiếu: Không thấy cơ chế công khai để dừng ChatGPT từ xa: REMOTE_CANCEL_UNKNOWN. Chưa thử hủy một lượt thật.

### P1-03 Hai phiên cùng dự án: PASS

- Hiện tượng: Phiên thứ hai bị từ chối BUSY.
- Nguyên nhân: Một khóa và một task cho cả dự án, giữ suốt lúc test chạy.
- Đã sửa: `lock_task`, `lock_project`, `rival`, `pick`, `conflicts` trong `session.rs`. Khóa riêng cho `modes.json` và `web-proof.json`.
- Kiểm thử: `two_sessions_of_one_project_work_side_by_side`, `the_same_file_changed_twice_is_a_conflict_and_nothing_is_merged`, `web_test.py`: hai phiên một dự án, hai phiên hai dự án
- Bằng chứng (unit, mock): Hai phiên sửa và test song song trong hai worktree. Cùng tệp thì CONFLICT, không in lệnh merge.
- Còn thiếu: không

### P1-04 CI và bằng chứng V5.1: PASS

- Hiện tượng: `docs/ci-local.json` trỏ commit V3 `64870e0`.
- Nguyên nhân: Không có kiểm tra nào so báo cáo với lịch sử Git.
- Đã sửa: `ci-local.sh` ghi SHA, tree, giờ UTC, số PASS, FAIL, SKIPPED từng bộ. `check_report_v51.py --ci`, `check_secrets.py`.
- Kiểm thử: `verify.sh` trên clone sạch
- Bằng chứng (local_integration): Xem `ci-local.json`. Báo cáo CI được commit sau, và `--ci` xác minh phần đổi sau SHA đó chỉ là tài liệu.
- Còn thiếu: không

## Số kiểm tra tự động

| Bộ | Số |
| --- | --- |
| `cargo test` | 84 |
| `web_test.py` Auto | 101 |
| `web_test.py` Think | 101 |
| `opencode_test.py` | 89 |
| `tunnel_test.py` | 36 |
| `browser_test.py` | 11 |

Lần CI: `docs/ci-local.json`, chạy trên máy của chủ repo, không phải GitHub Actions.

## Hiệu năng

Trung vị / p95, mili giây, V5 build từ `aa527d2` và V5.1 đo lần lượt trên cùng máy. Số đủ: [v5-1-bench.json](v5-1-bench.json).

| Việc | V5, 10k tệp | V5.1, 10k tệp | V5, 50k tệp | V5.1, 50k tệp |
| --- | --- | --- | --- | --- |
| `pack` | 1233 / 1328 | 1197 / 1385 | 4675 / 5519 | 4938 / 5409 |
| `status` | 4,4 / 10 | 5,4 / 8,2 | 5,3 / 11,7 | 5,2 / 14,4 |
| `follow` | 30 / 49 | 25 / 43 | 82 / 109 | 72 / 96 |
| MCP `search_text` | 232 / 291 | 211 / 235 | 1041 / 1133 | 1043 / 1198 |

p95 407 ms của `follow` ở báo cáo V5 không lặp lại khi đo lại chính V5, nên đó là nhiễu. V5.1 không nhanh hơn V5 đáng kể.

Lúc rảnh 15 giây, thẻ đang mở, PSS của cả nhóm tiến trình: `ntl web-host` 3,2 MiB và 0% CPU, `ntl mcp serve --web` 4,0 MiB và 0,53%, tunnel-client 19,9 MiB và 0,6%, trình duyệt không cửa sổ 202 MiB và 7,3%, OpenCode 386 MiB và 9,3%. Trang của host giả hỏi máy chủ thử 5 lần mỗi giây nên CPU trình duyệt cao hơn thực tế.

## Giới hạn

- `ntl` không đọc hay đổi được chế độ trên chatgpt.com. Người dùng chọn và xác nhận.
- `ntl` không dừng được ChatGPT từ xa, và không đọc được thông báo hết hạn mức: ghi UNKNOWN.
- Mỗi phiên OpenCode và mỗi chế độ cần một đoạn chat riêng, mở thẻ một lần.
- Phí Secure MCP Tunnel: tài liệu không nêu, ghi UNKNOWN. Hạn mức tài liệu nêu: 600 yêu cầu mỗi phút, 120 giây mỗi yêu cầu.
- Không có số đo yêu cầu suy luận trả phí nào ngoài provider bẫy. Trong `ntl open --web`, OpenCode chỉ có loopback. Hóa đơn không được kiểm tra.
