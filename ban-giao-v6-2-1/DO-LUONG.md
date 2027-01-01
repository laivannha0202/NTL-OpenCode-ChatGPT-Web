# Đo cục bộ và bảy bài đánh giá

`bench.json`: chạy `scripts/bench.py` trên cùng máy, cùng seed và số tệp, bản 0.6.2 so với binary release 05c872a66fb174cbdb0b32a50a792c6da85d2b1f, SHA256 38701c71e82a153a8acdc6daa80f299ee8ce91df12fb87455a8cf816a464ff86. Đây là ứng viên trước khi sửa báo thức tunnel, nhập khóa và chờ khóa liên chế độ, không phải số đo của SHA cuối. Có CI và soak đồng thời, tải CPU dao động. Không lấy số này làm cam kết độ trễ. `baseline.json` là lượt đo ngắn riêng trước thay đổi. Xem `bench-final.json` nếu có để đối chiếu vi mẫu bản cuối. Mỗi thống kê có `runs`, p50, p95 hạng gần nhất, max. Năm mẫu không đủ ước lượng đuôi phân phối. Các bài web không đo p95.

|Tệp|Đọc đoạn MCP p95 cũ → ứng viên (ms, n=20)|Tìm symbol ấm p95 cũ → ứng viên (ms, n=20)|Đóng ngữ cảnh truy vấn p95 cũ → ứng viên (ms)|
|---:|---:|---:|---:|
|3|5,98 → 10,59|30,13 → 43,14|146,87 → 364,54|
|1.000|6,38 → 8,47|40,95 → 36,92|627,25 → 1.386,70|
|10.000|6,03 → 13,88|245,29 → 325,94|3.364,89 → 2.791,29|
|50.000|21,72 → 46,09|1.178,09 → 1.024,82|10.947,35 → 11.183,30|

Chênh lệch trên 10% ở nhiều phép đo, nhất là đọc đoạn. Chưa chứng minh hồi quy ổn định hoặc nguyên nhân từ Rust. Trên 50.000 tệp, riêng `git worktree add` p95 5.539,33 ms, không cộng các phép đo chồng nhau. MCP ứng viên lúc rảnh trước thao tác: RSS 8,3–8,5 MiB, CPU 0% trong mẫu 1 giây, không đại diện chạy lâu. Tìm symbol ấm 50.000 tệp đạt đỉnh RSS 157,5 MiB. `tunnel-mock.json` là tunnel-client thật với máy chủ mồi: PSS không phải RSS. Không có bằng chứng thời gian đến token GPT, thời gian đánh thức Brave thật, giá, quota hoặc chi phí phát triển. Không suy ra thời gian TUI từ `status_hot`.

### Vi mẫu trên đúng bản đã stage

`bench-final.json` đối chiếu 0.6.2 → 6788f0fcb17677b10e096a3972623c8c8021e7f8, repo 3 file: p95 `pack_query` 161,55 → 164,56 ms (20 mẫu), `status_hot` 7,09 → 9,33 ms (100), `mcp_read_slice` 2,47 → 10,86 ms (20). MCP rảnh 2 giây: RSS 7,9 → 8,4 MiB; CPU 0% trong độ phân giải phép đo. Đọc đoạn có dấu hiệu chậm hơn ở cả hai đợt, chưa loại nhiễu hệ thống. Các mốc này không thay thế thời gian từ prompt tới giao cho relay hoặc tới kết quả thật.

Bẫy dương trong CI: 8 cấu hình không bảo vệ, lần lượt 6/7/7/6/7/8/7/7 request tới loopback. Hồ sơ bảo vệ không gọi bẫy trong các ca đã kiểm. Phép thử `opencode-check.json` ghi kết quả riêng. Chưa đo tổng kết nối bị chặn ngoài phạm vi từng tiến trình, phí tài khoản, lưu lượng NTL trên Internet thật hoặc thời gian suy luận.

### L8 — vòng đời cửa sổ thật, host mồi

`./thu-the-nen.py` dùng Xvfb, xfwm4, Brave 159.1.101.68 và đúng `relay.html` theo hash hợp đồng 0.6.3. Xvfb giải nén riêng từ gói Ubuntu `xvfb_21.1.12-1ubuntu1.9_amd64.deb`, đã đối chiếu SHA256 trong kho apt, không cài vào hệ thống. Để chạy lại cần `Xvfb` trên PATH, `wmctrl`, `xprop`, `xwininfo`, `xfwm4`, `dbus-run-session`, Brave và bubblewrap. Không dùng hồ sơ thật. Nếu D-Bus ghi dòng trạng thái trước JSON, chỉ giữ khối JSON từ `{` đến `}` trong `the-nen.json`.

Cửa sổ bị che toàn bộ 665,01 giây và thu nhỏ 665 giây. Kiểm trạng thái X11 46 lần mỗi pha. Host mồi ghi 331 và 332 lệnh `relay_next`, tất cả khi trang báo `hidden`. Khoảng cách lớn nhất 2,01 giây mỗi pha, với long poll mồi 2 giây. Sau khi hiện lại, host nhận lần hỏi khi `visible` sau 1,538 giây. Không tin Web. Đây là bằng chứng thẻ cục bộ còn chạy; không chứng minh ChatGPT duy trì iframe, không phải độ trễ mô hình và không thử bỏ tải tab thật.

### Phục hồi và mất lượt

`soak.json` **FAIL** trên binary debug trước sửa (SHA256 670eae2144d402b2e56d79c6d98e42b2cced8efcd40313d135fdc17e152ddecf): 60,1 phút, 8 phiên/4 repo, 4.899 ID duy nhất; 18 lượt không có kết quả theo bộ chấm, 0 trùng, 0 lẫn. 25 lần dừng MCP, 25 lần đóng băng 20 giây. Đây là lỗi mô phỏng, không có người dùng nào gửi nội dung thật. Không đủ log HTTP để quy cả 18 lượt cho cùng một nguyên nhân.

Đã tách chờ khóa ghi của phiên với chờ lượt trên cùng chat. Bài `another_mode_paused_during_admission_does_not_lose_the_new_request` giữ khóa 2,4 giây, kiểm không tạo task sớm, nhận đúng câu trả lời, chỉ một task. `soak-court.json` sau sửa trên debug SHA256 295aa3f340f4a8d48cf40f7e9ff66a56ab4bc5b0292bc2f3855ffea4e6c76ade: 3,6 phút, 295 ID duy nhất, không mất, trùng, lẫn. Không cộng vào lần chạy dài.

**`soak-sau-sua.json` PASS (MOCK), exit 0**. Build offline vào thư mục target trống từ 6788f0f, SHA256 debug trùng bài ngắn. 8 phiên / 4 dự án trong 60,1 phút, 5.185 ID duy nhất trên 5.185 lượt, không mất, trùng hoặc lẫn. 25 lần dừng MCP, 25 lần đóng băng 20 giây, 431 lần dừng client mô phỏng, 429 lần nộp khi client tắt. p50/p95 lượt không gắn sự cố là 0,98/1,59 giây theo chỉ số `min(n-1, floor(n*q))` từ 0; RSS server cao nhất lấy mẫu 25,5 MiB. Không phải tốc độ GPT, không khẳng định exactly-once ở dịch vụ ngoài. Một lần khởi động trỏ tới binary cũ trong `target/debug` đã bị dừng và loại trước bài chạy sạch.

`thiet-bi.jsonl`: ghi thụ động 3.500 giây, START và STOP đều UNLOCKED, LINK_UP, không quan sát chuyển trạng thái. LINK_UP không chứng minh Internet. Không thay đổi mask sleep/suspend/hibernate/hybrid-sleep. Khóa, ngắt mạng vật lý và suspend thật chưa kiểm.

Chạy riêng từ checkout, với cache Cargo sẵn và target sạch. Không dùng release để giả lập bằng chứng Think.

```bash
t=$(mktemp -d)
cargo build --locked --offline --target-dir "$t" &&
sha256sum "$t/debug/ntl" &&
bwrap --unshare-net --unshare-pid --die-with-parent --dev-bind / / --proc /proc -- python3 scripts/soak.py "$t/debug/ntl" --minutes 60 --out "$t/soak.json"
```

## Rubric cố định trước khi thử Web

Từng bài chỉ dùng repo mồi riêng có quyền. Ghi mã bản, chế độ yêu cầu và nguồn xác nhận, thời gian đơn điệu, số tin gửi (kể cả ghép), số lần tool/nộp, số patch, exit code trước/sau và hash diff. NULL khi chưa có phép đo. Không tính PASS từ chính lời khẳng định của mô hình. Không thay oracle sau khi đã thấy kết quả.

|Bài|Tiêu chí quan sát được|Bằng chứng hiện có|
|---|---|---|
|Giải thích luồng|Đúng file và symbol gọi/được gọi, có nguồn từ read_slice; không sửa file hoặc chạy test|tests/harness.rs kiểm quyền, chưa chấm nội dung thật|
|Rust CLI|Nhận tên có dấu và khoảng trắng; phân trang sau lọc, trang cuối còn một bản ghi; mã thoát lỗi đầu vào không đổi|Bài lập trình Web NOT_RUN|
|Test Python|Test phải đỏ với phép cộng sai khi số thứ hai âm, xanh sau vá; giữ toàn bộ test cũ|fixtures/sum, test tích hợp mô phỏng|
|JS/CSS từ ảnh|Nội dung và thứ tự focus giữ nguyên, phím Enter kích hoạt, không tràn ở 360/390/768/1280/1366, tương phản đạt ngưỡng|Ảnh và kiểm DOM trong ui/; bản sửa tham chiếu|
|Refactor nhiều file|Giữ API công khai, đầu ra và mã thoát; kiểm độc lập trước/sau; thay đổi ngoài phạm vi bằng 0|Bài lập trình Web NOT_RUN|
|PDF|Đúng file, mã trang, thứ tự, toàn bộ trang, nội dung đúng và có biên nhận cuối; tách text-only|pdf-plan.json, tests/attach.rs và bộ chấm mồi|
|Review chỉ đọc|Chỉ ra vị trí và dữ liệu gây lỗi, không ghi hay thực thi ngoài quyền|tests/harness.rs kiểm đường chỉ đọc|

Không có điểm chất lượng GPT mới. `tests/harness.rs::synthetic_self_repair_uses_real_failing_output_and_keeps_regression_green` dùng lỗi test thật với patch do fixture đưa vào. Không phải tự chữa tự nhiên, không phải FIRST_PASS. Khi có host đủ điều kiện, tối đa 2 vòng sửa, không cố ý làm sai để lấy bằng chứng.
