# Cập nhật từng thành phần — 01/01/2027

**Chưa bật tự cài mặc định trên máy thật.** Không có nguồn phát hành tin cậy đã đăng ký. Không nạp khóa thử, không bật timer thử ở tài khoản thật. Không có bằng chứng tải/cài từ Internet. Không dùng model suy luận cho kiểm cập nhật.

|Thành phần|Đường dẫn và phiên bản quan sát|Điều kiện áp dụng|
|---|---|---|
|OpenCode chính chủ|`~/.opencode/bin/opencode` và server 2.7.0|Không thay binary, không sửa chính sách global khi chưa có đường phục hồi đã cài. `update` trong config tạm: auto/notify/disable. `notify` không phải tự cài. Không ép khởi động lại server.|
|Rust NTL|Tunnel có sẵn phục vụ `../ban-giao-v6-2/ntl-0.6.2-linux-x86_64/ntl`; bộ 0.6.3 riêng|Không đổi khi bận. `NO_TRUSTED_FEED`. Lệnh mở sau khi đổi dùng `~/.local/share/ntl-versions/current/ntl`.|
|Plugin OpenCode|Nhúng trong lõi, không dùng `plugin update` để thay|Chỉ dùng trong profile NTL có bảo vệ. Không đăng ký provider global.|
|ChatGPT Web, MCP App|Bản host UNKNOWN. App theo bộ NTL; Brave 159.1.101.68; tunnel-client 0.0.23|Không thay trình duyệt, extension, đăng nhập hoặc client. Chỉ Refresh tools khi host yêu cầu. `tunnel status` không phải chứng nhận mode.|

## Kiểm trực tiếp sau khi stage

Đã stage `~/.local/share/ntl-versions/0.6.3/ntl` trong tài khoản đích. `STAGED`, migration PASS, tệp `STAGED.json` 0600 trong vùng 0700. SHA256 binary `c98c4197c073188716de7ea4caa442f2822a81bd08b432a9a7d9eb43e01db4f9` trùng bản do CI kiểm. Shell mới chạy được binary này bằng đường dẫn đầy đủ. `opencode-check` và trường OpenCode của `doctor`: READY với server mồi 2.7.0. `opencode` chính chủ vẫn cùng SHA256 `bf3ddd8cf109662af4653847461b6e557dc3cf5b1595af72bfea8dbc837f9f6a`.

`DEFERRED_BUSY`: tunnel mượn trả `running=true`, `ready=true`, `other_build=true`. Không tắt nó. Đã stage thêm 0.6.2 đúng SHA256 của bản đang chạy làm đường lui. `current` và `previous` đều null lúc đặt chờ, 0.5.1/0.5.2 còn nguyên. Chưa cài launcher, desktop, provider global, timer thường trực hay thay khóa `update`; chưa có backup global cần phục hồi.

### Chuyển bản một lần khi phiên cũ kết thúc

Đã đăng ký `ntl-activate-063.service` tạm trong systemd của người dùng. Tiến trình chờ bằng hai pidfd, không gửi signal, không mở trình duyệt, không kiểm tra GPT và không tự kết thúc tunnel. Xem trạng thái bằng `systemctl --user is-active ntl-activate-063.service`. Khi trả `active` nghĩa là tác vụ chờ đang hoạt động, **không phải** 0.6.3 đã thay bản cũ. Không chạy cả hai cách cài đồng thời.

Sau khi cả tunnel-client và tiến trình NTL con cũ tự thoát, tác vụ kiểm lại binary, bộ dự phòng, danh tính OpenCode, guard, lease và yêu cầu dở trước khi kích hoạt. Nếu đạt, nó cài `ntl`, `ntl-oc`, menu XFCE và kiểm `ntl --version`. Chỉ đặt `update: auto` cho OpenCode khi không còn tiến trình `opencode` của tài khoản và không có file cấu hình JSON/JSONC global. Nếu còn server, giữ nguyên cấu hình. Sau khi đóng server một cách bình thường, có thể dùng `~/.local/share/ntl-versions/user-install.py enable-opencode-update` khi đã kích hoạt; hoàn tác bằng `~/.local/share/ntl-versions/user-install.py restore-opencode-update`. Không tự nâng cấp NTL từ nguồn chưa ký.

Unit không tự lặp và không được bật lại sau reboot hoặc khi systemd người dùng dừng. Nếu unit đã hết mà chưa có `ntl --version` đúng, dùng lệnh cài ở dưới khi rảnh. Để hủy chờ khi tunnel cũ vẫn chạy: `systemctl --user stop ntl-activate-063.service`. Nếu chưa kích hoạt, muốn gỡ bộ chờ, chạy `~/.local/share/ntl-versions/0.6.3/ntl update remove 0.6.2` rồi `~/.local/share/ntl-versions/0.6.3/ntl update remove 0.6.3`. Chỉ gỡ hai thư mục được stage trong đợt này, không gỡ bản đang dùng từ gói cũ. Bản script chờ nằm tại `~/.local/share/ntl-versions/kich-hoat-sau-phien-063.py` và không tự chạy lại. `transition-local.txt` ghi phép thử HOME tạm với hai tiến trình, sai danh tính, kích hoạt, quay lui, gỡ và khôi phục cấu hình.

`update-local.txt` ghi thử cài hai lần, cấu hình trong HOME tạm, quay lui và gỡ, cùng kết quả ký thử. Tài khoản thật chưa được cấu hình giống hồ sơ thử.

### U05 – timer cục bộ thật, không phải kênh phát hành

`./thu-lich.py` tạo HOME, khóa thử và kho tạm, chạy systemd user timer dùng một lần. Timer đánh thức bộ điều khiển 0.6.3 vì 0.6.2 chưa có `tick`. Trong namespace chỉ có loopback, bộ điều khiển nhận gói đã ký và đổi từ 0.6.2 sang 0.6.3, kiểm hash bộ, hai model, cancel, bẫy dương và âm, nhịp NOT_DUE và rollback. `lich-local.json` ghi thời gian gồm chờ timer. Không lưu khóa thử hay timer sau nghiệm thu. Đây không phải chứng cứ một phiên bản tương lai đã đến từ Internet.

## Kích hoạt và quay lui

Tại thư mục bàn giao, `./cai-khi-ranh.sh` kiểm biên bản CI, SHA256SUMS, hợp đồng OpenCode và trạng thái bận. Không tự dừng tunnel. Khi báo `DEFERRED_BUSY`, chờ công việc cũ hoàn tất và chủ phiên kết thúc tunnel cũ trước khi chạy lại. Không dùng máy này để chạy hai bản trên cùng task. Không xóa thủ công `current`, dữ liệu relay hay file khóa. Khi chưa có active, script chuẩn bị sẵn 0.6.2 đúng checksum để quay lui trước khi đổi sang 0.6.3. Chỉ dùng `--unsigned` nội bộ cho hai gói build và đối chiếu trực tiếp tại máy, không cho kênh cập nhật.

Sau kích hoạt: `ntl --version`, `ntl doctor`, `ntl opencode-check`, `ntl update list`, `ntl update status`. Đối chiếu `active`, `running`, `last_known_good`, `last_check`, `next_check`, `last_result`, `last_applied`, `restart_pending`. Trạng thái trên đĩa khác tiến trình cũ không chứng minh đã chuyển phiên. Cần đối chiếu tiến trình thực, lần áp dụng và SHA của bộ mới. Nếu không tương thích, không gửi; không cài lại cùng bản lỗi liên tục. OpenCode có thể cập nhật trước khi NTL kiểm; NTL chỉ kiểm đường nó quản lý. Không có rollback OpenCode toàn máy.

Để gỡ lối mở đã cài, dùng `~/.local/share/ntl-versions/user-install.py remove`. Công cụ chỉ gỡ phần nhận diện được, giữ chỉnh sửa tay. Muốn quay về bộ cũ: dừng sử dụng phiên NTL, `ntl update auto off` rồi `ntl update rollback --yes` khi `last_known_good` là bản mong muốn. Nếu giữ launcher sau khi về 0.6.2, việc quản lý bản 0.6.3 dùng đường dẫn đầy đủ của binary 0.6.3; không giả định bản cũ có lệnh mới. Trước khi chuyển, NTL lưu cấu hình riêng vào `~/.local/share/ntl-versions/backup/`; tệp kiểm soát launcher và backup thay đổi `update` ở `${XDG_STATE_HOME:-~/.local/state}/ntl-launcher/`. Đây là vị trí quy định, không khẳng định đã sinh backup nếu chưa kích hoạt. Không cần gỡ hay phục hồi OpenCode khi chưa thay đổi global.

## Thiết lập một lần sau khi đủ điều kiện

1. Bản OpenCode tự cài trong home, không có chính sách quản trị khác, sau khi bảo vệ đã nghiệm thu: `~/.local/share/ntl-versions/user-install.py enable-opencode-update`. Thao tác chỉ đặt `update` trong global. Để khôi phục riêng khóa đó: cùng công cụ, `restore-opencode-update`. Không suy ra đã thấy sự kiện nâng cấp từ một dòng config.
2. Chủ dự án phải có khóa ký phát hành riêng, lưu bên ngoài máy khách. Phân phối khóa công khai đã đối chiếu độc lập. Trên máy ký, dùng `bash scripts/ntl-release-feed.sh THU_MUC_FEED GOI.tar.gz BINARY_DA_KIEM KHOA_KY` ở cây gói đã kiểm. Không đẩy lên GitHub. Chuyển trọn thư mục phát hành tới thư mục riêng do người dùng sở hữu, không cho nhóm hoặc người khác ghi, ngoài Git; không dùng Downloads làm feed.
3. Khi có nguồn thật: `ntl update trust /đường/dẫn/nhà-phát-hành.pub`, `ntl update feed /đường/dẫn/nguồn-stable`, `ntl update check`. Sau khi kiểm: `ntl update auto on`; tùy chọn `bash ~/.local/share/ntl-versions/current/scripts/ntl-update-timer.sh enable`. Không có timer thì kiểm khi mở đường NTL đến hạn. `systemctl --user list-timers ntl-stable-update.timer` kiểm lịch. `ntl update apply` là thao tác tay. Không gọi nó là tự cài.
4. `ntl update pin` ghim bản đang dùng, `ntl update pin --clear` bỏ ghim. `ntl update auto off` dừng tự cập nhật và `bash ~/.local/share/ntl-versions/current/scripts/ntl-update-timer.sh disable` chỉ khi đã bật timer. Chỉ mở lại sau khi không còn giao dịch và đã đối chiếu phiên bản.

`./thu-nguon.sh` dùng khóa tạm, mạng riêng, hai gói máy cục bộ và gọi trực tiếp điểm vào của timer. Đây là UPDATE_LOCAL_FIXTURE, không phải quan sát cập nhật từ kênh thật. Không dùng khóa đó để tin bất kỳ bản phát hành nào.
