# Ma trận V6

Sinh từ `docs/v6-report.json` bằng `scripts/check_report_v6.py --write`. Đừng sửa tay.

Ngày 2026-12-31, trên CaramOS 1.7 x86_64, OpenCode 2.7.0, Brave 159, tunnel-client 0.0.23, ChatGPT Free.

44 dòng kết quả thật: 32 PASS, 12 FAIL. Các dòng FAIL được giữ nguyên, kèm nguyên nhân. Mỗi yêu cầu được gửi đúng một lần, không có lần gửi trùng nào được thấy.

Thao tác ghép (gửi dòng `@ntl …` trong cửa sổ ChatGPT) và một lần bấm nút trong thẻ do công cụ thử làm thay người dùng, theo yêu cầu của chủ máy. Đó không phải là USER_CONFIRMED.

## 4 P0 và 8 P1

| Mục | Trạng thái | Loại bằng chứng | Đã thấy | Còn thiếu và cách thử |
| --- | --- | --- | --- | --- |
| P0-01 Thẻ nền và thu nhỏ | PASS | REAL_GPT_FREE, MOCK | Thẻ sống 9,1 phút liên tục khi cửa sổ thu nhỏ, hai lượt Auto trả lời trọn trong lúc đó. Bị che 10 phút: sống |  |
| P0-02 Ghép và quản lý cửa sổ | PARTIAL | REAL_GPT_FREE, MOCK | Cửa sổ ghép tự mở với dòng đã điền. Chat đã lưu tự mở lại từ Brave đóng hẳn, 0 thao tác, Auto và Think. Bản cuối: chat mới ghép nhận yêu cầu không cần bấm | Vẫn cần người dùng gửi dòng ghép một lần mỗi phiên và chép địa chỉ chat một lần cho `/ntl-chat`. Chưa có người dùng mới tự làm trọn. Thử: `ntl go auto` ở một repo mới |
| P0-03 Lập trình thật Auto và Think | PASS | REAL_GPT_FREE | Auto sửa 3 tệp, Think sửa 2 tệp, đỏ → xanh, bài thử độc lập đạt. Bản vá Auto đã đưa vào cây chính của repo mồi bằng `ntl take` |  |
| P0-04 Ngủ, thức, mất mạng | PARTIAL | REAL_GPT_FREE, MOCK, REAL_OPENCODE | Hai lần suspend S3 thật, thẻ được nghe lại 17 đến 26 giây sau khi thức, lượt gửi ngay sau đó trả lời trong 11 giây. Tunnel chết và đồng hồ nhảy 300 giây: tự thay, trong bài thử giả lập | Máy tự thức sau 7 đến 10 giây, trước hẹn giờ, nên chưa có lần ngủ dài. Thử: để máy ngủ trên 5 phút khi `ntl go` đang mở, thức dậy rồi gửi một yêu cầu |
| P1-01 Ảnh, PDF, tệp | PASS | REAL_GPT_FREE, REAL_OPENCODE | ChatGPT đọc đúng 2 ảnh ngẫu nhiên theo thứ tự và PDF chỉ có hình, ở Auto và Think. Bài UI sửa từ ảnh chụp: tràn ngang 842 → 0 px, vùng bấm 14 → 44 px, tương phản 1,25 → 15,9 |  |
| P1-02 Dashboard | PASS | REAL_BROWSER_FIXTURE, UNIT | Mọi trang ở 390 và 1366 px, sáng và tối, bàn phím, chỉ đọc cho tới khi mở khóa. Đã xem thêm với dữ liệu thật của máy |  |
| P1-03 Hồ sơ, khóa, tunnel | PARTIAL | UNIT, MOCK | Hồ sơ tách biệt, đổi qua lại không lẫn phiên, khóa cất trong tệp 0600 hoặc keyring giả lập | Chưa thử hai tài khoản ChatGPT thật và keyring thật. Thử: `ntl profile add`, rồi `ntl tunnel setup tunnel_… --store keyring` |
| P1-04 Skills và Harness | PASS | REAL_GPT_FREE, UNIT | 11 skill có sẵn, skill được chọn và gửi trong lượt Rust thật. Kế hoạch, giới hạn vòng, phát hiện lặp trạng thái đỏ chạy ở mã V6 |  |
| P1-05 Nhiều phiên | PASS | REAL_GPT_FREE, MOCK | Hai phiên thật chồng thời gian cùng sửa một tệp, CONFLICT hiện đúng, `--prefer` giải quyết. Hủy A không ảnh hưởng B |  |
| P1-06 Ngữ cảnh, chỉ mục, hiệu năng | PASS | UNIT, REAL_GPT_FREE | `search_text` p50 ở 1.000/10.000/50.000 tệp: 30/228/1192 → 9/61/279 ms. Hỏi tiếp không chép lại các yêu cầu trước |  |
| P1-07 Cập nhật và quay lại | PASS | MOCK, UNIT | Gói từ clone sạch: kiểm checksum và chữ ký, đặt cạnh bản cũ, đổi, quay lại 0.5.2, gỡ sạch, trong HOME tạm | Chữ ký dùng khóa thử. Dự án chưa có khóa phát hành chính thức, và chưa phát hành gì |
| P1-08 Tự cải tiến an toàn | PASS | REAL_GPT_FREE, UNIT | ChatGPT Auto sửa một lỗi cài sẵn trong bản sao Rust của ntl. Test xanh nhưng bài chấm riêng thấy còn sai một ca, một vòng nhận xét sửa xong. Không có gì tự cài | `improve check` xếp loại review, tức vẫn cần người đọc bản vá |

## L0 đến L13

| Mục | Trạng thái | Loại bằng chứng | Đã thấy | Còn thiếu và cách thử |
| --- | --- | --- | --- | --- |
| L0 Thẻ sống, mở lại, không cửa sổ mới | PASS | REAL_GPT_FREE, MOCK | `ntl go` mở trong 3 đến 5 giây khi thẻ còn sống |  |
| L1 Ping với nonce, đọc tệp ngẫu nhiên | PASS | REAL_GPT_FREE | Auto, chat mới, bản cuối: nonce tới máy, 24 ký tự ngẫu nhiên đúng | Think chưa có lần chạy riêng cho ca này. Thử: `scripts/live_v6.py --ntl ./ntl --mode think read` |
| L2 Yêu cầu tới đúng chat, câu trả lời đúng phiên | PASS | REAL_GPT_FREE | Auto và Think, kể cả bản cuối |  |
| L3 Hỏi tiếp, đóng rồi mở lại | PASS | REAL_GPT_FREE | Auto và Think, kể cả bản cuối |  |
| L4 Sửa nhiều tệp, đỏ → xanh | PASS | REAL_GPT_FREE | Auto và Think, bài thử độc lập đạt | Hai lượt này xanh ngay vòng đầu. Vòng đỏ rồi sửa lại trong cùng một lượt chỉ có bằng chứng MOCK |
| L5 /models và thứ tự đảo | PASS | REAL_GPT_FREE, MOCK | Hai chế độ cùng hiện, câu trả lời không lẫn sang chế độ kia |  |
| L6 Hủy khi hai phiên cùng chạy | PASS | REAL_GPT_FREE, MOCK | B trả lời bình thường, câu trả lời muộn của A bị từ chối |  |
| L7 Không fallback, không lộ khóa, dọn dẹp | PASS | MOCK, UNIT | Không có đường gọi khác ngoài phiên đã chọn. Khóa không nằm trong argv, môi trường, log. OpenCode không có mạng |  |
| L8 Nền, bị che, thu nhỏ, chat dài, mất chat | PARTIAL | REAL_GPT_FREE, MOCK | Thu nhỏ 9,1 phút, bị che 10 phút. Mất chat: xin ghép lại sau 2 phút, giả lập | Chat rất dài chưa đo. Thử: dùng một phiên trên 50 lượt rồi đóng Brave và chạy lại `ntl go` |
| L9 Mất mạng, tunnel chết, ngủ thật | PARTIAL | REAL_GPT_FREE, MOCK | Ngủ S3 thật 7 đến 10 giây, hai lần. Tunnel chết: giả lập | Như P0-04 |
| L10 Ảnh, PDF, UI | PASS | REAL_GPT_FREE | Ảnh tới được model, không chỉ tới relay: model đọc đúng số và hình ngẫu nhiên |  |
| L11 Cùng tệp, xung đột, đổi hồ sơ | PARTIAL | REAL_GPT_FREE, UNIT | Xung đột thật giữa hai phiên. Đổi hồ sơ: giả lập | Như P1-03 |
| L12 Dashboard, quyền, skills, tự đánh giá | PASS | REAL_GPT_FREE, REAL_BROWSER_FIXTURE, UNIT | Như P1-02, P1-04, P1-08 |  |
| L13 Cài sạch, nâng cấp, quay lại | PASS | MOCK, UNIT | `scripts/package_test.sh` với gói thật và bản 0.5.2 thật, HOME tạm. Bản thường của máy không bị đụng |  |

## Từng lượt thật với ChatGPT Free

| Ca | Chế độ | Kết quả | Trả lời sau, giây | Lần gửi | Lần bấm trong thẻ | Thẻ sống sẵn | Tự nối lại | Test | Ghi chú |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| L4 | auto | FAIL |  |  |  |  |  |  | công cụ thử dừng ở câu hỏi đồng ý chia sẻ, chưa gửi gì |
| L4 | auto | PASS | 174,4 | 1 | 0 | không |  | failed → passed |  |
| L4 | think | PASS | 206,0 | 1 | 0 | không |  | failed → passed |  |
| L10-anh | auto | PASS | 26,9 | 1 | 0 | có |  |  |  |
| L10-anh | think | PASS | 41,1 | 1 | 0 | có |  |  |  |
| L10-pdf | auto | PASS | 19,7 | 1 | 0 | có |  |  |  |
| L2 | auto | PASS | 39,9 | 1 | 0 | có |  |  |  |
| L3 | auto | PASS | 10,6 | 1 | 0 | có |  |  |  |
| L2 | think | PASS | 83,9 | 1 | 0 | không | chat |  |  |
| L3 | think | PASS | 41,0 | 1 | 0 | có | chat |  |  |
| L2 | auto | PASS | 12,6 | 1 | 0 | có | chat |  |  |
| L3 | auto | PASS | 10,6 | 1 | 0 | có | chat |  |  |
| L2 | auto | PASS | 12,6 | 1 | 0 | có | chat |  |  |
| L3 | auto | PASS | 11,6 | 1 | 0 | có | chat |  |  |
| L4-take | auto | PASS |  |  |  |  |  |  |  |
| L11 | auto | PASS | 63,4 / 54,2 | 1 / 1 | 0 / 0 |  |  |  |  |
| L6 | auto | PASS |  |  |  |  |  |  |  |
| L5 | auto | PASS | 23,7 | 1 | 0 | có | invite |  |  |
| L2 | think | FAIL | 26,8 | 1 | 0 | có | chat |  | kết quả không khớp, chưa rõ nguyên nhân |
| L3 | think | FAIL | 29,9 | 1 | 0 | có | chat |  | hiểu "câu ngay trước" là một câu cũ hơn. Đã sửa: gói việc kèm câu trả lời ngay trước |
| L2 | auto | PASS | 14,6 | 1 | 0 | có | invite |  |  |
| L3 | auto | PASS | 18,7 | 1 | 0 | có | invite |  |  |
| L2 | think | PASS | 43,1 | 1 | 0 | có | chat |  |  |
| L3 | think | FAIL | 16,7 | 1 | 0 | có | chat |  | hiểu "câu ngay trước" là một câu cũ hơn. Đã sửa: gói việc kèm câu trả lời ngay trước |
| L2 | think | PASS | 16,7 | 1 | 0 | có | chat |  |  |
| L3 | think | PASS | 16,7 | 1 | 0 | có | chat |  |  |
| L10-ui | auto | FAIL | 64,4 | 1 | 0 | không | invite |  | ChatGPT gọi view_attachment nhưng chỉ trả IMAGE_UNSUPPORTED. Đã sửa lời dẫn |
| L10-ui | auto | FAIL | 21,8 | 1 | 0 | có | invite |  | ChatGPT gọi view_attachment nhưng chỉ trả IMAGE_UNSUPPORTED. Đã sửa lời dẫn |
| L10-anh | auto | PASS | 18,8 | 1 | 0 | có | chat |  |  |
| L10-ui | auto | FAIL | 31,0 | 1 | 0 | có | invite |  | ChatGPT gọi view_attachment nhưng chỉ trả IMAGE_UNSUPPORTED. Đã sửa lời dẫn |
| L10-ui | auto | FAIL |  | 1 | 0 | có | invite |  | sửa xong, test đạt, nhưng câu trả lời không về OpenCode. Dừng tay sau 5 phút, ghi tay |
| L10-ui | auto | PASS | 447,7 | 1 | 0 | không | invite |  | 345 s trong số này là chờ người thử gửi dòng ghép |
| L12-rust | auto | FAIL | 193,6 | 1 | 0 | không | invite | unit failed → fmt passed → unit passed → fmt passed | test có sẵn xanh nhưng bản vá còn sai một ca |
| L12-rust | auto | FAIL | 90,1 | 1 | 0 | có | invite | unit failed → fmt passed → unit passed → fmt passed → unit passed | ntl khóa task khi test đang xanh, bản vá mới bị từ chối. Đã sửa |
| L12-rust | auto | PASS | 95,9 | 1 | 0 | có | invite | unit failed → fmt passed → unit passed → fmt passed → unit passed → unit passed → fmt passed → unit passed → fmt passed |  |
| L10-pdf | think | FAIL | 30,9 | 1 | 0 | có | chat |  | đọc đúng nhưng viết "vuông vàng" thay vì "hình vuông vàng", bài chấm quá cứng |
| L10-pdf | think | PASS | 16,8 | 1 | 0 | có | chat |  |  |
| L1 | auto | FAIL |  | 1 | 0 |  | invite |  | ChatGPT ping và đọc đúng tệp, nộp câu trả lời với turn_token không khớp; ntl báo STALE nên nó dừng. Đã sửa ntl. Ghi tay |
| L1 | auto | PASS | 235,2 | 1 | 1 | có | invite |  | ChatGPT viết 23 s sau khi mở thẻ và từ chối tin, phải bấm một lần. Đã sửa: chờ 25 s |
| L1 | auto | PASS | 68,8 | 1 | 0 | có | invite |  |  |
| L2 | auto | PASS | 27,0 | 1 | 0 | có | invite |  |  |
| L3 | auto | PASS | 32,2 | 1 | 0 | có | invite |  |  |
| L2 | think | PASS | 14,8 | 1 | 0 | có | chat |  |  |
| L3 | think | PASS | 36,3 | 1 | 0 | có | chat |  |  |

`before` và `after` của các dòng L10-ui nằm trong JSON.
Thời gian trả lời gồm cả lúc chờ thẻ và, ở chat mới, lúc chờ người thử gửi dòng ghép.

## Thời gian thẻ sống

| Tình huống | Bản | Kết quả |
| --- | --- | --- |
| Cửa sổ thu nhỏ | 0.5.2 | tắt sau khoảng 3 phút |
| Cửa sổ thu nhỏ | 0.6.0 | sống hết 9,1 phút đo |
| Cửa sổ bị che | 0.6.0 | sống hết 10 phút đo |
| Thẻ ngoài vùng nhìn | 0.6.0 | host tháo sau khoảng 4 phút, thẻ khác trực thay |

## Hiệu năng

Số đo đầy đủ trong `v6-bench.json`. `ntl mcp serve` lúc rảnh: PSS 5,0 MiB, CPU 0%.

Build bản sao để tự cải tiến: 100 giây lần đầu, 5,3 đến 5,5 giây cho lần test sau khi sửa một dòng.

## Chi phí

Không thấy lần gọi API model trả phí nào từ ntl. Phí tunnel và hóa đơn tài khoản: UNKNOWN, ntl không đọc được. Hạn mức Free còn lại: UNKNOWN.

## Số kiểm tra tự động

| Bộ | Số |
| --- | --- |
| opencode | 89 |
| web_auto | 140 |
| web_think | 136 |
| browser | 22 |
| dashboard | 29 |
| tunnel | 45 |
| cargo | 140 |

Lần CI: `docs/ci-local.json`, chạy trên máy của chủ repo từ clone sạch, không phải GitHub Actions.

## Giới hạn

- ChatGPT đôi khi không đưa được câu trả lời về. Mã vẫn an toàn trên máy, và OpenCode nói phải làm gì sau 90 giây.
- Câu trả lời về một khối, không chạy chữ dần.
- Bí mật nằm trong ảnh không bị phát hiện. Hãy xem ảnh trước khi gửi.
- `ntl improve check` không bắt được mọi kiểu làm yếu test.
- Liên kết đăng nhập dashboard thấy được trong danh sách tiến trình của chính user tối đa 60 giây.
- Phần tham khảo `references/` của skill không được gửi cho model.
- Plugin `ntl` ở ChatGPT của máy thử đang để Allow all: ChatGPT gọi tool không hỏi lại. Giới hạn thật nằm ở phía ntl.
