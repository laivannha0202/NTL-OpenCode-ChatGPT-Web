# NTL V6.2.1 — 0.6.3 Linux x86_64

Đây không phải chứng nhận FULL. Trạng thái cài và quay lui: **CAP-NHAT.md**. Kiểm SHA ở BUILD.json và SHA256SUMS; `sha256sum --check --strict SHA256SUMS` kiểm tính toàn vẹn bản sao, không thay thế xác minh nguồn. Gói ứng viên đầu do trợ lý build cục bộ. Không tải và chạy tệp cùng tên từ nơi khác.

## Mở và dùng

Không gõ `opencode` thường để gửi NTL. Server dùng chung có thể đọc provider, plugin, model phụ và chính sách khác trước khi hook của NTL chạy. Đăng ký provider ở đó không bảo đảm cách ly mạng. **NATIVE_UNPROTECTED**: không cài provider global, không đổi đường dẫn binary, alias, mặc định model hay quyền của provider khác.

Sau khi kích hoạt, từ repo đã cho phép: `ntl go` hoặc `ntl-oc`. Menu XFCE **OpenCode NTL** dùng danh sách dự án được cấp quyền, không lấy home làm repo. `ntl go auto` và `ntl go think` yêu cầu lựa chọn đầu phiên; chọn lại trong `/models` cho tin tiếp theo. Không dùng lệnh này để xác nhận danh tính mô hình phía dịch vụ. Muốn thử Auto phải tự chấp nhận chế độ mặc định của Web. Không có phí API được suy ra từ việc không thấy traffic ở bẫy.

- Chuẩn bị một lần: hồ sơ Free đăng nhập, quyền chia sẻ đúng repo, plugin và tunnel đúng bộ. Nếu host yêu cầu đăng nhập hay xác nhận thì tự thực hiện ở đúng hồ sơ. Không dán khóa, cookie hoặc mã ghép vào công cụ khác. Không chạy song song hai bản NTL trên cùng dữ liệu ghi.
- `ntl doctor`, `ntl modes`, `ntl tunnel status`, `ntl opencode-check` kiểm từng tầng. Lệnh cuối dùng profile mồi, không gọi GPT. `/ntl-chat`, `/ntl-pair` quản lý liên kết. `open_relay` chỉ ghép thẻ; không chọn Think.
- Ctrl+V chỉ khi chủ động dán. Nếu terminal giữ phím hoặc không có chỉ báo ảnh, dùng `/ntl-paste`, kiểm lại bằng `/ntl-files`. Không gửi khi thiếu tệp. Trước khi duyệt `/ntl-take`, xem `/ntl-report` và diff. Nếu xung đột, giữ cả hai bản, không áp đè. Nếu đã gửi mà mất kết nối, mở lại đúng phiên và kiểm báo cáo, không gửi lại để tìm câu trả lời. Hủy cục bộ không chứng minh host đã ngừng.
- `ntl skills list`, `ntl skills show qa`, `ntl skills disable qa`, `ntl skills enable qa` trong phạm vi dự án. Danh mục nhúng (`src/skills.rs`): review-code, sua-loi, frontend, backend, ui-tu-anh, qa, git-diff, toi-uu, tai-lieu, ra-soat-phong-thu, tu-danh-gia. Skill là chỉ dẫn, không phải quyền mở thêm file hoặc shell. Xem nguồn và phiên bản bằng show.

## Một lượt

```text
src/main.rs Cmd::Go → src/resume.rs::go → src/guard.rs::open
  ├─ src/guard/opencode_compat.rs: kiểm binary, plugin, provider, hủy và bẫy
  ├─ OpenCode standalone + plugin/ntl-web/server.ts → loopback có xác thực
  │  → src/web_host.rs Host::serve → src/relay.rs::queue
  └─ src/resume.rs Recovery::tick khi có việc → Brave dùng hồ sơ NTL
     src/relay.html ↔ tunnel-client ↔ src/mcp.rs::call_tool ↔ relay_next, relay_sent
     ChatGPT Web → MCP theo quyền task → submit_reply → src/relay.rs::reply
     → lưu → src/web_host.rs Host::wait → TUI → xem /ntl-report → duyệt /ntl-take
```

`ui/message` có thể gửi ngay; `send=false` có thể nối vào nháp. Không có trường chọn Think theo tin trong đặc tả đã đối chiếu. Xác nhận cục bộ 7 ngày, thẻ sống, ping, thời gian chờ hoặc một tin trước đó đều không đủ. Không tự kích hoạt Think, không lén gửi Auto. Không suy backend từ nhãn. Trên tài khoản đích chưa quan sát tin nào ở đợt mới; bấm/dán/cuộn/thẻ còn lại đều **UNKNOWN**, không phải 0. Xem SOURCES.md.

|Khả năng|Bằng chứng|Giới hạn|
|---|---|---|
|Mở chat mới, active/new|Hợp đồng MCP; browser_test.py với thẻ mồi|Chưa có bootstrap Web thật trên repo mới|
|Mở lại chat đã lưu|Brave headless mồi; đúng link khi có lượt, không mở lúc rảnh|Không chứng minh host còn login|
|Chuẩn bị nháp và gửi|Đặc tả send; Web thật NOT_RUN|Không trộn nháp, không dùng đường gửi thứ hai|
|Auto|AUTO_DEFAULT_REQUESTED, nguồn UNKNOWN nếu thiếu bằng chứng|Không chứng minh backend|
|Think lần đầu và tiếp theo|WAITING_FOR_THINK trong đường thật thiếu bằng chứng; mock tách riêng|Không có điều khiển theo tin đã xác minh|
|Tool và lời cuối|TUI thật + MCP giả, kiểm lưu lại và hủy|Không phải câu trả lời thật|

## Thử lại đúng phần thiếu

Dùng `n=$HOME/.local/share/ntl-versions/0.6.3/ntl` khi bản đó đã stage. `python3 "${n%/*}/scripts/live_v62.py" --ntl "$n" --mode auto --dry-run ui` chỉ xét điều kiện cũ. Không bỏ `--dry-run` để cố chuyển tunnel hoặc giả lập nghiệm thu R1. Khi host có bằng chứng mode hợp lệ mới thử R1 qua TUI từ repo mồi được cấp quyền, Brave đóng. Dán `ui/truoc-390.png` và gửi một lần:

> Sửa menu trên ảnh để màn hình 390 px không tràn ngang, giữ nguyên nội dung và không làm hỏng desktop. Tìm đúng component, viết hoặc bổ sung test, sửa trong worktree riêng, chạy lại kiểm tra và trả về thay đổi cùng những gì chưa xác minh.

`ui/sau-390.png` là bản tham chiếu sửa bằng CSS trong fixture, **không phải** GPT sửa. `ui/controls.json` đo DOM, focus, kích hoạt, nội dung, tràn và tương phản. `pdf-plan.json` cố định A/B/C Auto, C Think. Chỉ xem trang ảnh đã giao có checksum đúng, không dùng OCR hay metadata làm đáp án. Chạy ở checkout: `python3 scripts/pdf_grade_test.py`; `cargo test --locked --test attach --test harness --test v61 --test v62`. Lỗi thời gian: `baseline-time.txt` dùng 01/01/2027; sau sửa `card_status` ẩn tuổi thẻ nếu không biết. Đây là lúc thấy thẻ, không phải lúc nhận câu trả lời hay xác nhận chế độ.

Đo thụ động: `"${n%/*}/scripts/device_watch.py" --seconds 720 > thiet-bi.jsonl`. Chỉ ghi thay đổi LockedHint, trạng thái link và độ chênh BOOTTIME với MONOTONIC, không điều khiển máy. Nếu người dùng chủ động thực hiện, đối chiếu lượt ban đầu ở `/ntl-report` sau khi khôi phục. Mỗi tình huống khóa, mất mạng, ngủ, che và thu nhỏ cần biên bản độc lập. Không thay trạng thái mask. Link up không đồng nghĩa Internet hoạt động.

Số đo tại checkout: `python3 scripts/bench.py "$n" --baseline ../ban-giao-v6-2/ntl-0.6.2-linux-x86_64/ntl --sizes 3,1000,10000,50000 --idle 1 --out /tmp/ntl-do-lai.json`. p50 là trung vị, p95 hạng ceil(0,95×n); xem n từng dòng, không suy p95 Web từ số liệu cục bộ. Dùng Rust 1.101, MSRV 1.89, cache Cargo/Bun theo lockfile, git, bubblewrap, OpenCode, Brave, Poppler, X11, xclip, Xephyr, XFCE Terminal, VS Code, tunnel-client cho bộ kiểm đầy đủ. Build offline sau khi có cache; phiên Web cần Internet. Xem `ma-tran.md`, `bao-cao.json`, `ci-local.json`.
