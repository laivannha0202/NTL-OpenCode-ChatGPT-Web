# Nghiệm thu V6.2.1 — 6788f0fcb17677b10e096a3972623c8c8021e7f8

0 tin Web mới. Cột cũ chỉ là V6.2. Ô trống hoặc null: chưa đo; không phải số 0. PASS chỉ áp dụng trong loại kiểm ghi ở cùng dòng. Xem chi tiết và SHA trong bao-cao.json, tổng không cộng trùng ở ci-local.json.

|ID|Cũ|Đợt này|Loại|Bằng chứng|Giới hạn|
|---|---|---|---|---|---|
| P0-01 | PASS | NOT_RUN | PRIOR_VERSION | V6.2: PASS | Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới |
| P0-02 | PARTIAL | PARTIAL | SIMULATED | Đối chiếu L0/L5/R1 | Thiếu nghiệm thu Web của bản này |
| P0-03 | PASS | NOT_RUN | PRIOR_VERSION | V6.2: PASS | Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới |
| P0-04 | PARTIAL | PARTIAL | SIMULATED | Đối chiếu L6/L9/R3 | Thiếu nghiệm thu Web của bản này |
| P1-01 | PARTIAL | PARTIAL | SIMULATED | Đối chiếu L10/R4 | Thiếu nghiệm thu Web của bản này |
| P1-02 | PASS | NOT_RUN | PRIOR_VERSION | V6.2: PASS | Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới |
| P1-03 | PARTIAL | PARTIAL | SIMULATED | Đối chiếu L11/R5 | Thiếu nghiệm thu Web của bản này |
| P1-04 | PASS | NOT_RUN | PRIOR_VERSION | V6.2: PASS | Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới |
| P1-05 | PASS | NOT_RUN | PRIOR_VERSION | V6.2: PASS | Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới |
| P1-06 | PARTIAL | PARTIAL | SIMULATED | Đối chiếu L4/L12 | Thiếu nghiệm thu Web của bản này |
| P1-07 | PASS | NOT_RUN | PRIOR_VERSION | V6.2: PASS | Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới |
| P1-08 | PASS | NOT_RUN | PRIOR_VERSION | V6.2: PASS | Chưa tái chứng minh toàn bộ điều kiện cũ trên Web mới |
| ATT-01 | PASS | PASS | SIMULATED | tests/attach.rs, tests/v61.rs, tests/v62.rs | Không phải đường clipboard và host thật |
| ATT-02 | PASS | PASS | SIMULATED | tests/attach.rs, tests/v61.rs, tests/v62.rs | Không phải đường clipboard và host thật |
| LOCAL-A | BLOCKED | BLOCKED | STATIC | Không đổi thiết lập GitHub | REMOTE_UNVERIFIED |
| LOCAL-B | PASS | PASS | STATIC | ci-local.json: no_actions | Kiểm cục bộ, không suy ra trạng thái GitHub |
| LOCAL-C | PASS | PASS | STATIC | ci-local.json: package, package_test | Kiểm cục bộ, không suy ra trạng thái GitHub |
| LOCAL-D | PASS | PASS | STATIC | ci-local.json: reports, check_docs | Kiểm cục bộ, không suy ra trạng thái GitHub |
| L0 | PARTIAL | PARTIAL | SIMULATED | browser, web_auto, web_think | Chưa có bằng chứng Think từng tin và repo mới dùng tài khoản thật |
| L1 | PASS | BLOCKED | SIMULATED | Tách ping khỏi quyền đọc trong tests/profile.rs | Tổng đài cũ; chưa kiểm nonce qua host thật |
| L2 | PASS | PARTIAL | REAL_TUI_MOCK_HOST | web_auto, web_think | Không tính host mồi là phản hồi Web |
| L3 | PASS | PARTIAL | REAL_TUI_MOCK_HOST | web_auto, web_think: go, resume | Chưa có hai tin Think thật liên tiếp |
| L4 | PARTIAL | PARTIAL | SIMULATED | tests/harness.rs: synthetic_self_repair | Phản hồi test thật, người viết patch mô phỏng; chưa chứng minh tự chữa tự nhiên |
| L5 | PASS | PARTIAL | REAL_TUI_MOCK_HOST | /models, chuyển hai chiều, kiểm Think không có bằng chứng | Chưa có mode từng tin trên Web |
| L6 | PASS | PARTIAL | SIMULATED | tests/manual.rs, web_auto, web_think | Hủy máy không chứng minh host dừng |
| L7 | PASS | PARTIAL | REAL_TUI_MOCK_HOST | opencode, đối chứng bẫy và launcher | Không bao phủ server opencode dùng chung; không suy ra hóa đơn |
| L8 | PARTIAL | PARTIAL | SIMULATED | the-nen.json: Brave thật + relay.html, Xvfb/xfwm4, 665 giây che và 665 giây thu nhỏ | Host mồi; chưa kiểm host ChatGPT tháo thẻ, chat dài hoặc bỏ tải |
| L9 | PARTIAL | PARTIAL | SIMULATED | Soak trước sửa FAIL 18/4899; Sau sửa 60.1 phút, 5185 ID; mất 0, trùng 0, lẫn 0 | Host mồi. Khóa hơn 5 phút, mất mạng vật lý và suspend thật không suy từ soak. |
| L10 | PARTIAL | PARTIAL | REAL_TUI_MOCK_HOST | terminals, tests/attach.rs, ui/controls.json, pdf-plan.json | Xephyr không phải desktop đang dùng; không gọi mô hình đọc PDF |
| L11 | PARTIAL | PARTIAL | SIMULATED | tests/profile.rs, tests/harness.rs | Hai tài khoản thật và overlap Web NOT_RUN |
| L12 | PASS | PARTIAL | SIMULATED | dashboard, tests/context.rs, tests/harness.rs | Chưa thấy tự chữa sau patch sai tự nhiên |
| L13 | PASS | PASS | STATIC | ci-local.json, BUILD.json, SHA256SUMS | Không có workflow local; không kết luận Actions từ xa |
| R1 | PARTIAL | BLOCKED | REAL_TUI_MOCK_HOST | Ảnh mồi trước/sau, UI tham chiếu | NATIVE_UNPROTECTED; không có patch do GPT tạo |
| R2 | PASS | PARTIAL | SIMULATED | browser: cửa sổ theo phiên và thẻ đã lưu | Chưa đảo hai repo trên Web |
| R3 | PASS | PASS | SIMULATED | tests/v61.rs: an_answer_that_was_stored_but_not_shown_is_read_again_without_a_new_turn; tests/manual.rs | Chỉ phạm vi host mồi |
| R4 | PASS | PARTIAL | SIMULATED | tests/attach.rs, tests/v62.rs | Điểm ngắt chỉ dùng debug; chưa nhận ảnh qua host thật |
| R5 | PASS | PARTIAL | SIMULATED | opencode, profile, tunnel, modes | Chưa có quota hoặc login hết hạn thật |
| U01 | — | PARTIAL | SIMULATED | user_install_test.py; package_test | JSON/JSONC riêng; không đăng ký provider vào server chung |
| U02 | — | BLOCKED | REAL_TUI_MOCK_HOST | terminals, web_auto, web_think | Chỉ đường bảo vệ; không có phép thử native đủ điều kiện |
| U03 | — | PARTIAL | SIMULATED | opencode_test.py: đổi dấu vết | Không có hai bản chính thức A/B được kiểm |
| U04 | — | PARTIAL | REAL_TUI_MOCK_HOST | opencode-check, bẫy provider, dấu vết binary | Không hứa tương thích API tương lai |
| U05 | — | PASS | SIMULATED | tests/update.rs U05; thu-nguon.sh; thu-lich.py và lich-local.json | UPDATE_LOCAL_FIXTURE; timer systemd thật, bộ điều khiển 0.6.3, không phải nguồn Internet |
| U06 | — | PASS | SIMULATED | tests/update.rs U06, archive và chữ ký | Nguồn thử riêng |
| U07 | — | PARTIAL | SIMULATED | tests/update.rs U07: tranh khóa và phiên bận | Chưa đo tất cả điểm ghi đồng thời ngoài thực tế |
| U08 | — | PARTIAL | SIMULATED | tests/update.rs U08: gián đoạn và cách ly | Không cắt điện hoặc làm đầy đĩa thật |
| U09 | — | PARTIAL | REAL_TUI_MOCK_HOST | opencode-check và bẫy độc lập | Không đo hóa đơn |
| U10 | — | PARTIAL | STATIC | STAGED 0.6.3, dự phòng 0.6.2; tác vụ chờ sau phiên; CAP-NHAT.md | DEFERRED_BUSY, chưa kích hoạt launcher hoặc provider native |
