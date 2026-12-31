# Ma trận V6.1

Sinh từ `v6-1-report.json` bằng `scripts/report_v61.py build`. Không sửa tay.

Ứng viên: `d2510a60e00cde692ad592794cd940abd255a450b821118f91fc3786be641814`, phiên bản ntl 0.6.1, mã `3554bfbb8463703d72a9c43262e75a8cac7ceaac`, cây sạch: có.
OpenCode opencode v2.7.0, Brave Browser 159.1.101.68, tunnel-client 0.0.23+72a71696e39463b60e1b9a9eb87fe98d75c3aec1, rustc 1.101.0 (4fe83d837 2026-12-22).

| Mục | Trạng thái | Bằng chứng | Đã chứng minh | Còn thiếu |
| --- | --- | --- | --- | --- |
| P0-01 Mở, ghép, khôi phục phiên | PARTIAL | REAL_GPT_FREE, REAL_OPENCODE, REAL_BROWSER_FIXTURE, MOCK | Auto: repo chưa từng ghép, thẻ sống và Brave đã đóng đều chạy với 0 thao tác ngoài OpenCode, mỗi câu một tin. Repo mới có một câu hỏi quyền chia sẻ trong terminal. Think: phiên đã ghép chạy lại với 0 thao tác. | Think ở repo mới vẫn cần người dùng bật Think và bấm gửi một lần. Tài khoản chưa có đoạn chat NTL nào vẫn ghép tay lần đầu. Mất đăng nhập ChatGPT chỉ thử bằng trang giả. |
| P0-02 Kết quả bền trong OpenCode | PASS | REAL_GPT_FREE, UNIT, MOCK | Câu trả lời giữ 7 ngày, đọc lại bằng /ntl-report sau khi tắt hoặc giết OpenCode. Thử lại cùng yêu cầu không tạo lượt mới. Thiếu lời GPT ghi REPLY_MISSING. Hủy không mất câu trước. | - |
| P0-03 Chạy nền, ngủ, mất mạng | PARTIAL | REAL_GPT_FREE, MOCK, REAL_BROWSER_FIXTURE | Cửa sổ thu nhỏ hơn 10 phút rồi hỏi: trả lời được ở cả hai chế độ. Soak hơn 60 phút có sự cố không mất, trùng hay lạc lượt. Mất tunnel tự nối lại trong bài thử. Màn hình khóa: yêu cầu được giữ, không mở trình duyệt. | Lần ngủ S3 thật 83 phút trong ngày chỉ đo việc nối lại tunnel và thẻ bằng bản phát triển, không có câu hỏi nào đang chờ và ntl go không mở. Chưa rút mạng thật khi ChatGPT đang làm. Màn hình khóa làm Brave ngừng chạy trên máy này; việc tự gửi sau khi mở khóa mới thử bằng bài giả lập. RAM máy chủ tăng khoảng 4 MiB trong giờ soak, chưa đo lâu hơn. |
| P0-04 Một ứng viên sạch, báo cáo từ máy | PASS | UNIT, MOCK, REAL_GPT_FREE | Binary nghiệm thu là đúng binary trong gói, đối chiếu SHA256 với tiến trình MCP trước và sau mỗi ca. Bộ chấm bắt đủ 17 kiểu báo cáo sai. | - |
| ATT-01 Một giới hạn cho tệp dán thẳng và khay | PASS | UNIT | Đếm theo byte gốc, số tệp và số trang PDF của cả hai đường. Test đỏ trên 8482bd8, xanh ở V6.1. | - |
| ATT-02 Khay không mất tệp khi giao việc hỏng | PASS | UNIT | Sập ở 6 điểm và lỗi đĩa ở 3 điểm: tệp hoặc còn trong khay, hoặc đã nằm trong đúng một lượt. | - |
| P1-01 Tích hợp OpenCode, không tốn phí | PASS | REAL_OPENCODE, REAL_GPT_FREE | Khóa giả ở 8 nguồn: opencode thường gọi bẫy, ntl go và ntl open 0 lần. Cài thử, gỡ sạch và giữ nguyên cấu hình có sẵn trong HOME tạm. | - |
| P1-02 Ảnh, PDF, tệp | PASS | REAL_GPT_FREE, REAL_OPENCODE, UNIT | Bitmap từ clipboard qua Ctrl+V, ảnh thả, khay, PDF chỉ có hình: GPT mở đúng ID tệp và đọc đúng số, hình, màu, vị trí. Sửa giao diện từ ảnh, đo lại ở 390 và 1366 px. | Ctrl+V thử bằng một terminal giả lập với X server riêng, không thử từng phần mềm terminal. |
| P1-03 Trang quản trị | PASS | REAL_BROWSER_FIXTURE, UNIT | Mở bằng địa chỉ thường, cấp quyền bằng số gõ trong terminal. Không bí mật trong URL, lịch sử hay argv. | - |
| P1-04 Hồ sơ, đăng nhập, tunnel, keyring | PARTIAL | UNIT, REAL_BROWSER_FIXTURE, MOCK | Hai hồ sơ giả A → B → A không lẫn dữ liệu. Khóa giả cất, đọc và xóa được trong keyring thật của desktop. | Chưa có hai tài khoản ChatGPT thật để thử chuyển qua lại. |
| P1-05 Tiến độ, hủy, kết quả | PASS | REAL_GPT_FREE, REAL_OPENCODE | OpenCode hiện các giai đoạn có thật và tóm tắt cuối. Câu trả lời về một khối, giao diện không giả vờ stream. | - |
| P1-06 Nhiều dự án và phiên | PASS | REAL_GPT_FREE, MOCK | Hai phiên thật cùng repo, 8 phiên trên 4 dự án trong soak. Cùng sửa một tệp thì báo CONFLICT và không ghi đè. | - |
| P1-07 Skill, vòng sửa, hiệu năng | PASS | UNIT, MOCK, REAL_GPT_FREE | Chọn đúng skill, references đọc khi cần. Bản vá đầu sai, bản thứ hai đạt trong cùng task và qua bài chấm ngoài; vòng thứ tư bị chặn. | Ca bản vá đầu sai là client giả: ChatGPT thật sửa đúng ngay lần đầu ở mọi ca đã chạy. |
| P1-08 CI, gói, nâng cấp, quay lại | PARTIAL | UNIT, MOCK | CI cục bộ từ clone sạch, gói cài ở HOME tạm, nâng 0.6.0 lên 0.6.1 rồi quay lại, task vẫn đọc được. | GitHub Actions không khởi động được job nào: GitHub báo tài khoản bị khóa vì vấn đề thanh toán. |

## Ca thật với ChatGPT Free bằng ứng viên

| Ca | Chế độ | Lần | Kết quả | Giây | Tin gửi | Thao tác ngoài OpenCode | Đoạn chat | Nguồn chế độ | Lý do hỏng |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| L0-A-dong | auto | 1 | PASS | 41.1 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L0-A | auto | 1 | PASS | 16.9 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L1 | auto | 1 | PASS | 16.9 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L2 | auto | 1 | PASS | 16.9 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L3 | auto | 1 | PASS | 10.8 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L4-nho | auto | 2 | PASS | 39.9 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L0-B | auto | 1 | PASS | 10.8 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L2-B | auto | 1 | PASS | 10.8 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L0-C | auto | 1 | PASS | 29.8 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| R2 | auto | 1 | PASS | 29.8 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L10-clip | auto | 2 | PASS | 21.2 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L10-khay | auto | 3 | PASS | 24.3 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L10-anh | auto | 2 | PASS | 28.5 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L10-pdf | auto | 2 | PASS | 27.4 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L4 | auto | 2 | PASS | 55.5 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L10-ui | auto | 2 | PASS | 78.8 | 1 | 0 | mới, do thẻ mở | UNKNOWN | - |
| L0-C | think | 2 | PASS | 17.0 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| R2 | think | 2 | PASS | 17.0 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L0-B | think | 1 | PASS | 26.5 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L2-B | think | 1 | PASS | 26.5 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L10-clip | think | 2 | PASS | 26.5 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L4 | think | 2 | PASS | 46.3 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| L11 | auto | 1 | PASS | [31.6, 81.7] | [1, 1] | [0, 0] | đã ghép | MODE_USER_CONFIRMED | - |
| L6 | auto | 1 | PASS | - | - | - | đã ghép | MODE_USER_CONFIRMED | - |
| L5 | auto | 1 | PASS | 8.7 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| NEN-THU-NHO | auto | 1 | PASS | 11.9 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |
| NEN-THU-NHO | think | 1 | PASS | 11.9 | 1 | 0 | đã ghép | MODE_USER_CONFIRMED | - |

Trong lúc phát triển còn 12 kết quả của bản khác, 2 lần FAIL, giữ trong `v6-1-report.json`. Chúng không được tính vào nghiệm thu.

## Phép thử không cần tài khoản

CI cục bộ trên `3554bfbb8463703d72a9c43262e75a8cac7ceaac`: PASS, máy của chủ repo, không phải GitHub Actions.

| Nhóm | Đạt |
| --- | --- |
| opencode | 99 |
| web_auto | 141 |
| web_think | 136 |
| browser | 28 |
| dashboard | 33 |
| tunnel | 47 |
| cargo | 166 |
| reports_and_docs | 27 |
| package | 21 |
| Tổng | 698 |

Soak 61.1 phút, 8 phiên trên 4 dự án, loại MOCK: 5361 lượt, mất 0, trùng 0, lạc phiên 0. p50 0.94 giây, p95 1.5 giây trên 2206 lượt không có sự cố. Sự cố đã gây: MCP bị giết 26 lần, đứng hình 20 giây 25 lần, giết OpenCode 447 lần, nộp khi OpenCode tắt 443 lần. RAM của máy chủ cao nhất 15.3 MiB.

## Hiệu năng so với 0.6.0

| Phép đo | 0.6.0 | 0.6.1 |
| --- | --- | --- |
| pack_query, 1000 tệp, p50 / p95 ms (20 lần) | 322.02 / 562.31 | 321.82 / 438.6 |
| status_hot, 1000 tệp, p50 / p95 ms (100 lần) | 5.43 / 15.13 | 7.97 / 14.29 |
| follow, 1000 tệp, p50 / p95 ms (20 lần) | 33.27 / 62.05 | 25.83 / 61.11 |
| mcp_search_text, 1000 tệp, p50 / p95 ms (20 lần) | 7.96 / 8.23 | 8.24 / 22.71 |
| mcp_find_symbol_cold, 1000 tệp, p50 / p95 ms (5 lần) | 51.92 / 100.81 | 49.21 / 51.94 |
| mcp_find_symbol_warm, 1000 tệp, p50 / p95 ms (20 lần) | 20.81 / 21.47 | 20.95 / 21.51 |
| MCP lúc rảnh, 1000 tệp, RSS / CPU | 8.4 MiB / 0.0% | 8.0 MiB / 0.0% |
| pack_query, 10000 tệp, p50 / p95 ms (20 lần) | 1170.28 / 1431.65 | 1141.18 / 1266.62 |
| status_hot, 10000 tệp, p50 / p95 ms (100 lần) | 7.52 / 18.52 | 6.52 / 8.24 |
| follow, 10000 tệp, p50 / p95 ms (20 lần) | 24.08 / 51.11 | 30.5 / 55.53 |
| mcp_search_text, 10000 tệp, p50 / p95 ms (20 lần) | 59.82 / 64.98 | 59.01 / 64.77 |
| mcp_find_symbol_cold, 10000 tệp, p50 / p95 ms (5 lần) | 371.37 / 412.14 | 365.07 / 396.29 |
| mcp_find_symbol_warm, 10000 tệp, p50 / p95 ms (20 lần) | 161.25 / 172.04 | 164.03 / 171.06 |
| MCP lúc rảnh, 10000 tệp, RSS / CPU | 8.3 MiB / 0.0% | 8.2 MiB / 0.0% |
| pack_query, 50000 tệp, p50 / p95 ms (5 lần) | 4175.71 / 5572.76 | 4418.05 / 5246.39 |
| status_hot, 50000 tệp, p50 / p95 ms (100 lần) | 4.16 / 8.1 | 4.67 / 6.34 |
| follow, 50000 tệp, p50 / p95 ms (5 lần) | 59.41 / 106.68 | 56.76 / 60.93 |
| mcp_search_text, 50000 tệp, p50 / p95 ms (20 lần) | 274.09 / 287.92 | 276.63 / 286.32 |
| mcp_find_symbol_cold, 50000 tệp, p50 / p95 ms (5 lần) | 1633.51 / 1757.99 | 1364.56 / 1405.54 |
| mcp_find_symbol_warm, 50000 tệp, p50 / p95 ms (20 lần) | 771.68 / 809.93 | 593.59 / 607.26 |
| MCP lúc rảnh, 50000 tệp, RSS / CPU | 8.3 MiB / 0.0% | 8.2 MiB / 0.0% |
| Cỡ binary, MiB | 8.12 | 8.24 |
