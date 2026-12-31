# Ma trận V5.2

Sinh từ `docs/v5-2-report.json` bằng `scripts/check_report_v52.py --write`. Đừng sửa tay.

Ngày 2026-12-31, trên CaramOS 1.7 x86_64, OpenCode 2.7.0, Brave 159, tunnel-client 0.0.23, ChatGPT Free. Binary đã thử thật: 0.5.2, build từ mã của `f9825d6`. Hàng cần một lần cuộn đo với `ab2df36`.

## Thao tác của từng lượt thật

| Chế độ | Lượt | Thẻ còn sống | Dán mã | Bấm gửi | Cuộn | Duyệt | Đăng nhập | Cửa sổ mới | Gõ được sau, giây | Trả lời sau, giây | Kết quả |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| auto | ghép lại, chat cũ không khôi phục được | không | 1 | 0 | 0 | 0 | 0 | 0 | 3,4 | 169 | PASS |
| think | ghép lại, trước bản sửa 12 giây | không | 1 | 1 | 0 | 0 | 0 | 0 | 3,4 | chưa đo | FAIL |
| think | ghép lại, sau bản sửa 12 giây | không | 1 | 0 | 0 | 0 | 0 | 0 | 3,6 | 209 | PASS |
| auto | thẻ chết, tự mở đoạn chat đã lưu | không | 0 | 0 | 0 | 0 | 0 | 0 | 3,4 | 26 | PASS |
| auto | thẻ chết, chat đã dài, tự mở đoạn chat đã lưu | không | 0 | 0 | 1 | 0 | 0 | 0 | 3,8 | chưa đo | PARTIAL |
| auto | mở lại | có | 0 | 0 | 0 | 0 | 0 | 0 | 3,4 | 10 | PASS |
| auto | tiếp theo | có | 0 | 0 | 0 | 0 | 0 | 0 |  | 8 | PASS |
| think | mở lại | có | 0 | 0 | 0 | 0 | 0 | 0 | 3,6 | 13 | PASS |
| think | tiếp theo | có | 0 | 0 | 0 | 0 | 0 | 0 |  | 9 | PASS |
| think | mở lại, đổi thứ tự repo | có | 0 | 0 | 0 | 0 | 0 | 0 | 3,4 | 12 | PASS |
| auto | mở lại, đổi thứ tự repo | có | 0 | 0 | 0 | 0 | 0 | 0 | 3,4 | 9 | PASS |

Hai lượt ghép lại mất lâu vì OpenCode chờ chat cũ đủ 2 phút rồi mới đưa mã. Mở hai cửa sổ chat mới để ghép không tính vào cột Cửa sổ mới.
Lượt Think trước bản sửa bị ChatGPT từ chối tin tự động và cần một lần bấm. Không bấm, lượt bị hủy, không gửi gì. Suy luận: ChatGPT còn đang viết nốt câu trả lời cho `open_relay`.
Trong sáu lượt có thẻ còn sống, không ai chạm vào cửa sổ ChatGPT. Số bấm gửi lấy từ nhật ký lượt, số cửa sổ đếm qua trình quản lý cửa sổ. Không có yêu cầu duyệt nào của ChatGPT; quyền plugin lần gần nhất được ghi là Allow all, ở V5.1.
Lúc ghép, thao tác dán, bấm Think và Enter do công cụ thử làm thay người dùng. Người dùng thật vẫn phải tự làm các bước đó.
Hàng cần cuộn không gửi yêu cầu nào: chỉ đo thẻ có trở lại không. Trang mở ở cuối đoạn chat, thẻ NTL nằm phía trên nên chưa chạy, và sống lại ngay sau một lần cuộn.

| Mục tiêu với thẻ còn sống | Auto | Think |
| --- | --- | --- |
| 0 dán, 0 bấm gửi, 0 cuộn, 0 cửa sổ mới | PASS | PASS |

## Các tình huống khác

| Tình huống | Trạng thái | Bằng chứng |
| --- | --- | --- |
| Brave và tunnel cùng tắt | PARTIAL | Thật: `ntl go auto` gõ được sau 5,6 giây, tunnel và cửa sổ tự bật lại, OpenCode báo từng bước. Thẻ không tự sống lại vì phiên trình duyệt trước không còn đoạn chat đó. Yêu cầu bị hủy ở QUEUED, không gửi |
| V5.1: mở lại sau khi tắt Brave | FAIL | Thật: sau 45 giây không thẻ nào sống lại. Đây là lý do có bước mở đoạn chat đã lưu |
| Khôi phục các thẻ cũ của trình duyệt | PASS | Brave thật trên profile tạm: `--restore-last-session` đưa trang cũ trở lại sau cả TERM và KILL. `browser_test.py` |
| Máy ngủ thật | NOT_RUN | Không tự cho máy ngủ. Thẻ im dưới 90 giây được thử với host giả: 20 giây không nghe thấy thì OpenCode báo CHỜ THẺ |
| Thẻ sống bao lâu khi không ai nhìn cửa sổ | PARTIAL | Thật, với `ab2df36`: bị cửa sổ khác che suốt 8 phút, thẻ vẫn hỏi đều, nhịp dưới 6 giây. Khi cửa sổ bị thu nhỏ, thẻ tắt sau 5 phút và cần cuộn lại |
| Tunnel lỗi, tunnel của bản khác, restart | PASS | `tunnel_test.py`: khóa bị từ chối, tunnel điếc, tunnel chết giữa phiên, tunnel do bản khác để lại |
| Hai repo cùng chế độ, một repo nhiều phiên | PASS | `tests/v52.rs`, `web_test.py`, `live_web_test.py`. Bài thử script đỏ 11 ca trước khi sửa |
| Xác nhận chế độ quá 7 ngày | PASS | `tests/v52.rs`: báo rõ, không bắt ghép lại, `--trial` vào đúng phiên cũ |
| Tin cậy bị thu hồi, phiên bị xóa, bản clone | PASS | `tests/v52.rs`: không mở phiên nào của nơi khác, không tái dùng ID đã mất |
| Yêu cầu trùng, trả lời muộn, hủy | PASS | `tests/v5.rs`, `tests/v51.rs`, `web_test.py` |
| Provider bẫy | PASS | `opencode_test.py`, `web_test.py`: cấu hình độc hại của dự án không vào được phiên |
| Tiến độ, tệp, test và diff trong OpenCode | PARTIAL | `web_test.py` với OpenCode thật và host giả. Chưa chạy lượt sửa mã với ChatGPT thật trên V5.2 |

## Số kiểm tra tự động

| Bộ | Số |
| --- | --- |
| `cargo test` | 91 |
| `web_test.py` Auto | 136 |
| `web_test.py` Think | 136 |
| `opencode_test.py` | 89 |
| `tunnel_test.py` | 42 |
| `browser_test.py` | 21 |

Lần CI: `docs/ci-local.json`, chạy trên máy của chủ repo, không phải GitHub Actions.

## Giới hạn

- Đừng thu nhỏ cửa sổ ChatGPT của `ntl`. Để nó nằm dưới cửa sổ khác thì được.
- Lần đầu mỗi repo và mỗi chế độ vẫn phải ghép một đoạn chat và bật Think bằng tay. Đây không phải tự động hoàn toàn.
- ChatGPT chỉ chạy thẻ đang nhìn thấy. `ntl` mở đúng đoạn chat đã lưu nhưng trang mở ở cuối, nên đoạn chat đã dài cần một lần cuộn lên tới thẻ. `ntl` không cuộn thay được vì nó không điều khiển trang.
- Chọn `auto` hay `think` chỉ chọn đoạn chat. Chế độ thật do người dùng đặt trên web và xác nhận.
- Thẻ đang mở từ trước bản này chỉ nhận phần sửa nút Gửi sau khi bấm **Refresh** ở plugin.
- Mã mở thẻ hết hạn và chỉ dùng một lần, nhưng ghép lại một phiên thì đoạn chat mới chỉ biết phần tóm tắt do `ntl` ghi, không biết hội thoại cũ.
