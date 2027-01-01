# Ma trận V6.2

Sinh từ `v6-2-report.json` bằng `scripts/report_v62.py build`. Không sửa tay.

Ứng viên: `7d632f92cde4d77630acda446f830b69b531332bd19b2bc8f1a8eb8867535aa7`, ntl 0.6.2, mã `c2a9fd24a78477d85b7a961ee94ad254b5d2ce76`.
OpenCode opencode v2.7.0, Brave Browser 159.1.101.68, tunnel-client 0.0.23+72a71696e39463b60e1b9a9eb87fe98d75c3aec1, rustc 1.101.0 (4fe83d837 2026-12-22).

| Mục | Trạng thái | Loại | Đã thấy | Còn thiếu |
| --- | --- | --- | --- | --- |
| P0-01 Hai model trong /models, đổi qua lại cùng TUI | PASS | WEB_REAL, LOCAL, MOCK | Một ntl go có đủ hai model. Auto → Think → Auto trong cùng TUI và cùng phiên: ba câu trả lời khác nhau, mỗi lượt gửi một lần, 0 lần bấm. | Model chọn đoạn chat đã ghép. NTL không tự bật Think trên trang ChatGPT. |
| P0-02 Ghép, mở lại, ít cửa sổ, nguồn chế độ trung thực | PARTIAL | WEB_REAL, USER_CONFIRMED, LOCAL, MOCK | Repo mới với Auto, thẻ sống và Brave đã đóng: 0 thao tác ngoài OpenCode. Brave đóng thì từ 0 lên đúng 1 cửa sổ ở cả hai chế độ. | Think ở repo mới cần người dùng bật Think và gửi một lần: host không có API chọn hay đọc chế độ. Đoạn chat Auto do thẻ mở ghi nguồn chế độ UNKNOWN. Mất chat và hết đăng nhập chỉ thử bằng trang giả. |
| P0-03 Nhiều phiên, xung đột, tách riêng | PASS | WEB_REAL, LOCAL, MOCK | Auto và Think sửa hai repo, hai khoảng từ SENT tới trả lời giao nhau thật. Hai phiên sửa cùng tệp: báo CONFLICT, giữ cả hai bản vá, người dùng chọn. Hủy một phiên, phiên kia vẫn xong. | Ca thật có hai lượt chồng nhau. Tám luồng chỉ thử với host giả. |
| P0-04 Không mất, không gửi trùng, phục hồi | PARTIAL | WEB_REAL, LOCAL, MOCK | Đóng OpenCode khi ChatGPT đang làm rồi mở lại: đọc đúng câu đã lưu, không gửi lại. Giết tunnel-client rồi hỏi: tự nối lại, gửi một lần. Cửa sổ thu nhỏ 11 phút vẫn trả lời. Soak 61 phút có sự cố: 0 lượt mất, trùng hay lạc. | Chưa thử khóa hoặc ngủ máy trên 5 phút, rút mạng thật, và cửa sổ bị che 11 phút bằng ứng viên này. ChatGPT gỡ thẻ đúng lúc nó cầm yêu cầu thì ntl báo DELIVERY_UNKNOWN và để bạn quyết định. |
| P1-01 Ảnh clipboard, kéo thả, PDF trên terminal thật | PARTIAL | WEB_REAL, LOCAL | Ctrl+V một bitmap trong cửa sổ xfce4-terminal và VS Code thật. Hai ảnh đúng thứ tự, PDF chỉ có hình và khay được mở đủ. Sửa giao diện từ ảnh ở cả hai chế độ, đo lại ở hai cỡ màn hình. | PDF ở Auto đạt 1 trên 3 lần: cả ba lần ChatGPT đều mở tệp, một lần không nộp câu trả lời, một lần đọc sai. PDF ở Think đạt. Hai cửa sổ terminal chạy trong một màn hình X lồng để không đụng clipboard của người dùng. XFCE thử thật với Auto, VS Code với Think. Kéo thả thử bằng đường dẫn mà terminal dán vào, không bằng chuột. |
| P1-02 Tệp đính kèm bền và tách phiên | PASS | WEB_REAL, LOCAL | Khay nhớ chế độ. Tệp chọn cho Auto không sang Think khi chưa được chuyển bằng lệnh. | - |
| P1-03 Bằng chứng chế độ, hồ sơ, tunnel, keyring | PARTIAL | WEB_REAL, USER_CONFIRMED, LOCAL, MOCK | Ghi riêng chế độ được yêu cầu, nguồn xác nhận và hạn. Hạn được xét ở từng yêu cầu. Hai hồ sơ giả A → B → A không lẫn dữ liệu. | Chưa có tài khoản ChatGPT thật thứ hai để đổi qua lại. Bài keyring không nằm trong nhóm kiểm tra cục bộ vì cần desktop. |
| P1-04 Dashboard và điều khiển trong OpenCode | PASS | LOCAL, MOCK | Dashboard hiện nguồn chế độ và điều đang chờ. Mở bằng địa chỉ thường, không bí mật trong URL hay argv. Các lệnh /ntl-* chạy trong OpenCode thật. | Trình duyệt thật, dữ liệu giả. |
| P1-05 Tiến độ thật, kết quả gọn | PASS | WEB_REAL, LOCAL, MOCK | Các giai đoạn hiện theo sự kiện thật. Thời gian tính từ lúc bắt đầu, kèm số lần đã gửi. | Câu trả lời về một khối, không hiện dần từng chữ. |
| P1-06 Skill, context lớn, tự sửa | PARTIAL | WEB_REAL, LOCAL, MOCK | Ca thật: test đỏ, vá nhiều tệp, test xanh, bài chấm ngoài đạt. Bản vá đầu sai rồi sửa tiếp trong cùng task đạt với client giả. Đo tới 50.000 tệp. | ChatGPT thật vá đúng ngay lần đầu ở mọi ca, nên vòng sửa sau bản vá hỏng chưa có bằng chứng thật. |
| P1-07 Bằng chứng, bộ chấm, kiểm tra cục bộ | PASS | LOCAL | Mỗi ca có tên, nhóm thiếu ca thì hỏng. Bộ chấm bắt được các báo cáo cố ý làm sai: nhầm chế độ, gửi hai lần, chồng nhau giả, bỏ quên ảnh, khác binary. | - |
| P1-08 Gói Linux, nâng cấp, quay lại | PASS | LOCAL | Gói tạo từ clone sạch, không mạng. Trong HOME tạm: cài, nâng từ 0.6.1, quay lại, gỡ, việc cũ vẫn đọc được. | Gói cần glibc 2.39 trở lên. |
| ATT-01 Một giới hạn cho tệp dán thẳng và khay | PASS | LOCAL | Đếm chung byte gốc, số tệp và số trang PDF của hai đường. | - |
| ATT-02 Khay không mất tệp khi giao việc hỏng | PASS | LOCAL | Sập giữa chừng hoặc lỗi đĩa: tệp còn trong khay, hoặc nằm trong đúng một lượt. | - |
| LOCAL-A Tắt Actions trong cài đặt của repo | BLOCKED | - | API công khai: ba lần chạy, đều hỏng, không lần nào đang chạy. main không đòi check nào. | REMOTE_UNVERIFIED: máy không có quyền quản trị repo. Chủ repo tắt ở Settings → Actions → General. |
| LOCAL-B Không còn workflow | PASS | LOCAL | Không có trong cây, index, HEAD và gói. Thêm lại thì kiểm tra hỏng. | origin/main còn hai tệp cho tới khi nhánh này được đưa lên. |
| LOCAL-C Kiểm tra và đóng gói không cần GitHub | PASS | LOCAL | Clone sạch trong vùng không có mạng, chỉ dùng cache phụ thuộc đã chuẩn bị. | - |
| LOCAL-D Chuyển đủ các bước workflow cũ | PASS | LOCAL | Bảng ánh xạ từng bước cũ sang lệnh tại máy. | - |
| L0 Bốn trạng thái khởi động | PARTIAL | WEB_REAL, MOCK | A, B, C với Auto và B, C với Think chạy thật. | A với Think cần ghép tay một lần. D chỉ thử với trang giả. |
| L1 Plugin thật đọc đúng repo | PASS | WEB_REAL | Gọi ping và đọc mã ngẫu nhiên không có trong câu hỏi. | - |
| L2 Hỏi và nhận trong cùng phiên | PASS | WEB_REAL | Một tin gửi, một câu trả lời đúng. | Think thử ở repo đã ghép. |
| L3 Hỏi tiếp, mở lại | PASS | WEB_REAL | Câu sau dùng chi tiết của câu trước. Mở lại vẫn đúng phiên. | - |
| L4 Sửa nhiều tệp | PARTIAL | WEB_REAL, MOCK | Test đỏ, vá, test xanh, diff. Cây chính không đổi khi chưa /ntl-take. | L4-retry chỉ có với client giả. |
| L5 Đổi model | PASS | WEB_REAL, MOCK | L5-positive chạy thật. L5-negative: chế độ chưa ghép thì không gửi sang chế độ kia. | L5-negative dùng host giả. |
| L6 Hủy | PASS | WEB_REAL, MOCK | Hủy khi ChatGPT đang viết. Phiên khác xong bình thường, câu trả lời muộn bị từ chối. | Host không xác nhận đã dừng: REMOTE_CANCEL_UNKNOWN. Các thời điểm hủy khác dùng host giả. |
| L7 Kiểm soát đường gọi và phí | PASS | LOCAL, MOCK | Khóa giả ở nhiều nguồn và provider bẫy: 0 yêu cầu khi chạy ntl go. opencode thường có gọi bẫy. | opencode thường không được bảo vệ. |
| L8 Chạy nền | PARTIAL | WEB_REAL, MOCK | Thu nhỏ 11 phút rồi hỏi, cả hai chế độ. | Cửa sổ bị che và chat rất dài chưa đo riêng. |
| L9 Mất kết nối | PARTIAL | WEB_REAL, MOCK | Tunnel chết trước khi gửi và OpenCode đóng khi đang làm. | Ngủ máy, khóa lâu và rút mạng thật: NOT_RUN. |
| L10 Ảnh, khay, PDF, sửa giao diện | PARTIAL | WEB_REAL, LOCAL | Tập tệp đã mở đối chiếu với tập tệp đã gửi. | PDF ở Auto đạt 1 trên 3 lần: cả ba lần ChatGPT đều mở tệp, một lần không nộp câu trả lời, một lần đọc sai. PDF ở Think đạt. Mỗi terminal thật thử với một chế độ. |
| L11 Nhiều dự án và phiên | PARTIAL | WEB_REAL, LOCAL | Tách riêng, xung đột và chồng nhau đều có ca thật. | L11-profile chỉ thử với hai hồ sơ giả. |
| L12 Dashboard, skill, tự cải tiến | PASS | LOCAL, MOCK | Trình duyệt thật với dữ liệu giả. Tự cải tiến chạy trên bản sao. | Không dùng hồ sơ cá nhân thật. |
| L13 Gói và kiểm tra tại máy | PASS | LOCAL | Cài, nâng cấp, quay lại, gỡ, checksum và manifest. | - |
| R1 Ảnh → sửa giao diện → kết quả tại chỗ | PARTIAL | WEB_REAL | Một câu lệnh kèm ảnh, sửa HTML và CSS, đo lại độc lập, trả lời trong TUI ở cả hai chế độ. | Model chọn bằng lệnh ntl go, ảnh đưa vào như khi kéo thả. Chưa gộp /models và Ctrl+V vào cùng một ca; hai bước đó đạt ở ca riêng. |
| R2 Mở lại khi Brave đóng | PASS | WEB_REAL, MOCK | Từ 0 lên đúng 1 cửa sổ, đúng phiên OpenCode cũ. Với Auto, câu hỏi đi vào một đoạn chat mới kèm lịch sử khi đoạn chat trước do thẻ mở. | - |
| R3 TUI ngắt, kết quả còn | PASS | WEB_REAL, MOCK | Mở lại đọc đúng câu đã lưu, không lượt mới. Kết quả muộn sau khi hủy bị từ chối. | - |
| R4 Khay và tệp trực tiếp qua lỗi giao việc | PASS | LOCAL | Lỗi gây bằng fixture, phục hồi, đúng thứ tự, mỗi tệp dùng một lần. | Không gây lỗi với ChatGPT thật. |
| R5 Mỗi lỗi một chỉ dẫn | PASS | LOCAL, MOCK | Quyền, chế độ, hạn xác nhận, khóa, tunnel, provider lạ và đổi hồ sơ: dừng và nói cách sửa, không gửi sang nơi khác. | Hết hạn mức thật không được tạo ra để thử. |

## Ca thật với ChatGPT Free bằng ứng viên

Một lượt có thể chứng minh vài ca, nên số dòng không phải số tin đã gửi. `script` chỉ gõ vào OpenCode; việc người dùng làm ở cửa sổ khác trong lúc đó không được quan sát.

| Ca | Chế độ | Lần | Kết quả | Giây | Tin gửi | Bấm trong thẻ | Cửa sổ trước → sau | Nguồn chế độ | Ghi chú |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| L0-C | auto | 3 | PASS | 15.1 | 1 | 0 | 0 → 1 | UNKNOWN | đoạn chat mới do thẻ mở |
| R2 | auto | 3 | PASS | 15.1 | 1 | 0 | 0 → 1 | UNKNOWN | đoạn chat mới do thẻ mở |
| L5-positive | auto+think | 7 | PASS | - | 3 | 0 | 1 → 2 | auto: UNKNOWN, think: USER_CONFIRMED_PROFILE | - |
| L0-B | auto | 3 | PASS | 14.3 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L9-tunnel | auto | 5 | PASS | 24.9 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L0-A | auto | 3 | PASS | 14.2 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L1 | auto | 3 | PASS | 14.2 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L2 | auto | 3 | PASS | 14.2 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L3 | auto | 3 | PASS | 12.1 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L4-nho | auto | 3 | PASS | 35.5 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| R3 | auto | 5 | PASS | - | 1 | 0 | - | UNKNOWN | đoạn chat mới do thẻ mở |
| L4 | auto | 4 | PASS | 57.6 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L4 | think | 4 | PASS | 53.4 | 1 | 0 | 2 → 2 | USER_CONFIRMED_PROFILE | - |
| L11-overlap | auto+think | 4 | PASS | - | 2 | 0 | - | - | chồng nhau 47.8 giây |
| L10-ui | auto | 3 | PASS | 67.5 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L10-anh | auto | 3 | PASS | 21.7 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| L10-pdf | auto | 3 | FAIL | - | - | - | - | - | DỪNG: hết giờ, không gửi lại |
| L10-khay | auto | 3 | PASS | 20.6 | 1 | 0 | - | UNKNOWN | đoạn chat mới do thẻ mở |
| L10-xfce | auto | 4 | PASS | 16.4 | 1 | 0 | 2 → 2 | UNKNOWN | xfce4-terminal 1.1.3 (Xfce 4.18) |
| L10-pdf | auto | 4 | FAIL | 15.3 | 1 | 0 | 2 → 2 | UNKNOWN | ảnh 1: số; ảnh 1: trên phải; ảnh 1: trên trái; ảnh 1: dưới phải |
| L0-C | think | 3 | PASS | 27.1 | 1 | 0 | 0 → 1 | USER_CONFIRMED_PROFILE | - |
| R2 | think | 3 | PASS | 27.1 | 1 | 0 | 0 → 1 | USER_CONFIRMED_PROFILE | - |
| L1 | think | 3 | PASS | 26.1 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | - |
| L2 | think | 3 | PASS | 26.1 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | - |
| L3 | think | 3 | PASS | 33.6 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | - |
| L0-B | think | 3 | PASS | 26.0 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | - |
| R3 | think | 3 | PASS | - | 1 | 0 | - | USER_CONFIRMED_PROFILE | - |
| L10-ui | think | 3 | PASS | 53.7 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | - |
| L10-anh | think | 3 | PASS | 20.6 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | - |
| L10-pdf | think | 2 | PASS | 27.1 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | - |
| L10-khay | think | 2 | PASS | 23.9 | 1 | 0 | - | USER_CONFIRMED_PROFILE | - |
| L10-vscode | think | 2 | PASS | 16.3 | 1 | 0 | 1 → 1 | USER_CONFIRMED_PROFILE | 1.151.1 |
| L11-conflict | auto | 3 | PASS | 28.1 / 52.6 | [1, 1] | [0, 0] | - | - | - |
| L6 | auto | 3 | PASS | - | - | - | - | - | - |
| NEN-THU-NHO | auto | 3 | PASS | 13.2 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |
| NEN-THU-NHO | think | 3 | PASS | 19.5 | 1 | 0 | 2 → 2 | USER_CONFIRMED_PROFILE | - |
| L10-pdf | auto | 5 | PASS | 18.5 | 1 | 0 | 2 → 2 | UNKNOWN | đoạn chat mới do thẻ mở |

Lượt khác nhau trong bảng: 30. Các bản bị loại trước ứng viên này đã dùng thêm 72 lượt, không tính vào nghiệm thu. L6, L11-conflict và ca DỪNG không ghi mã lượt, nên số tin thật cao hơn một ít.

Ca hỏng ở các bản bị loại:

- L5-positive auto+think, bản `a27d9c51a09b`: lượt 2 think: không thấy đúng chuỗi
- R3 auto, bản `e080b8a5857c`: DỪNG: yêu cầu chưa tới đoạn chat trong 180 giây
- L9-tunnel auto, bản `e080b8a5857c`: DỪNG: hết giờ, không gửi lại
- NEN-THU-NHO auto, bản `132e3f56ced6`: MCP server sau tunnel không chạy đúng binary này
- NEN-THU-NHO think, bản `132e3f56ced6`: MCP server sau tunnel không chạy đúng binary này

## Kiểm tra cục bộ

`c2a9fd24a78477d85b7a961ee94ad254b5d2ce76`: PASS, máy của chủ repo, không mạng ngoài.

| Nhóm | Ca đạt |
| --- | --- |
| no_actions | 7 |
| cargo | 177 |
| reports | 75 |
| plugin | 1 |
| tunnel | 47 |
| opencode | 106 |
| web_think | 167 |
| dashboard | 33 |
| terminals | 12 |
| web_auto | 172 |
| browser | 36 |
| package | 22 |
| Tổng | 855 |

Soak 61.1 phút với host giả, 8 luồng trên 4 dự án, mỗi phiên OpenCode có một Auto và một Think: 5378 lượt, mất 0, trùng 0, lạc 0. p50 0.94 giây, p95 1.53 giây. Sự cố: MCP bị giết 26 lần, đứng hình 20 giây 25 lần, giết OpenCode 447 lần, nộp khi OpenCode tắt 445 lần. RAM máy chủ cao nhất 14.9 MiB.

## Hiệu năng so với 0.6.1

| Phép đo | 0.6.1 | 0.6.2 |
| --- | --- | --- |
| pack_query, 1000 tệp, p50 / p95 ms (20 lần) | 287.42 / 411.03 | 324.98 / 515.53 |
| status_hot, 1000 tệp, p50 / p95 ms (100 lần) | 5.99 / 7.2 | 6.27 / 8.55 |
| follow, 1000 tệp, p50 / p95 ms (20 lần) | 48.21 / 57.42 | 48.04 / 79.4 |
| mcp_search_text, 1000 tệp, p50 / p95 ms (20 lần) | 9.51 / 10.83 | 9.0 / 9.67 |
| mcp_find_symbol_cold, 1000 tệp, p50 / p95 ms (5 lần) | 54.37 / 58.7 | 53.96 / 58.17 |
| mcp_find_symbol_warm, 1000 tệp, p50 / p95 ms (20 lần) | 24.15 / 26.92 | 22.31 / 24.1 |
| MCP lúc rảnh, 1000 tệp, RSS / CPU | 8.0 MiB / 0.0% | 7.9 MiB / 0.0% |
| pack_query, 10000 tệp, p50 / p95 ms (20 lần) | 1236.16 / 1409.59 | 1215.14 / 1347.59 |
| status_hot, 10000 tệp, p50 / p95 ms (100 lần) | 5.87 / 7.97 | 5.64 / 6.75 |
| follow, 10000 tệp, p50 / p95 ms (20 lần) | 28.71 / 49.53 | 33.46 / 44.37 |
| mcp_search_text, 10000 tệp, p50 / p95 ms (20 lần) | 64.1 / 66.31 | 60.21 / 64.53 |
| mcp_find_symbol_cold, 10000 tệp, p50 / p95 ms (5 lần) | 391.01 / 407.13 | 384.4 / 521.37 |
| mcp_find_symbol_warm, 10000 tệp, p50 / p95 ms (20 lần) | 164.88 / 179.91 | 166.5 / 178.92 |
| MCP lúc rảnh, 10000 tệp, RSS / CPU | 8.2 MiB / 0.0% | 8.0 MiB / 0.0% |
| pack_query, 50000 tệp, p50 / p95 ms (5 lần) | 5373.23 / 6031.93 | 4867.34 / 5605.85 |
| status_hot, 50000 tệp, p50 / p95 ms (100 lần) | 6.3 / 8.88 | 4.79 / 11.21 |
| follow, 50000 tệp, p50 / p95 ms (5 lần) | 62.26 / 101.31 | 61.16 / 68.03 |
| mcp_search_text, 50000 tệp, p50 / p95 ms (20 lần) | 292.64 / 303.64 | 296.7 / 334.95 |
| mcp_find_symbol_cold, 50000 tệp, p50 / p95 ms (5 lần) | 1345.9 / 1405.43 | 1315.53 / 1342.25 |
| mcp_find_symbol_warm, 50000 tệp, p50 / p95 ms (20 lần) | 563.52 / 600.18 | 575.63 / 587.71 |
| MCP lúc rảnh, 50000 tệp, RSS / CPU | 8.2 MiB / 0.0% | 7.9 MiB / 0.0% |
| Cỡ binary, MiB | 8.24 | 8.3 |

## GitHub

Actions bật: REMOTE_UNVERIFIED. `origin/main` là `8cc60d5570ffe4c593c4425b76c54d0ffb7a5194`, còn 2 tệp workflow: .github/workflows/ci.yml, .github/workflows/release.yml. Nhánh V6.2: 0 tệp.
