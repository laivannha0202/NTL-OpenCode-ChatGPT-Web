# Cập nhật và quay lại

## Bộ NTL

`ntl update status` cho biết bản đang chạy, bản active, nguồn, lần kiểm và lần áp dụng. `NO_TRUSTED_FEED` nghĩa là không tự cài. Không có nguồn Internet mặc định. Chỉ dùng `--unsigned` cho bản đầu tự build, đã đối chiếu SHA và nghiệm thu tại máy, không dùng cho tệp tải về.

```sh
# Từ thư mục đã giải nén và xác minh. Với bản ký, bỏ --local-sha256 và giá trị đi kèm.
scripts/install-bundle.py ../ntl-0.6.7-linux-x86_64.tar.gz --local-sha256 "$SHA256_DA_KIEM"
# Sau nghiệm thu, khi không còn phiên, task hoặc tunnel hoạt động:
scripts/install-bundle.py ../ntl-0.6.7-linux-x86_64.tar.gz --local-sha256 "$SHA256_DA_KIEM" --activate
ntl update list
ntl update rollback --yes
```

- `stage` giải nén cạnh bản cũ, chạy thử, thử chuyển cấu hình trên một bản sao không có khóa. Chưa đổi gì của bạn.
- `activate` chỉ đổi liên kết `~/.local/share/ntl-versions/current`, và từ chối khi còn yêu cầu đang chạy. Nó in ra lệnh để chạy bản đó. `~/.local/bin/ntl`, PATH và plugin của OpenCode thường không bị đụng tới.
- Lần đầu không có `previous`. `rollback` chỉ quay về bản đã kích hoạt trước đó. Nếu có lệnh cũ nằm ngoài cây quản lý, giữ nó, chuẩn bị đường lui rồi mới chuyển. Không dùng trình cài V6.2.1 trong thư mục lịch sử.
- `SHA256SUMS` nằm cùng chỗ với gói chỉ cho biết gói không hỏng, không cho biết ai làm ra nó. Có khóa của người ký thì `ntl update trust khóa.pub` rồi bỏ `--unsigned`.

Từ thư mục gói đã kích hoạt, dùng `scripts/user-install.py install` để tạo `ntl`, `ntl-oc` và **OpenCode NTL** trong menu XFCE. Lối này không chiếm tên `opencode`. Gỡ launcher và hoàn tác riêng khóa update nếu còn thuộc NTL: `~/.local/share/ntl-versions/user-install.py remove`. Bản sao cấu hình nằm trong `${XDG_STATE_HOME:-~/.local/state}/ntl-launcher`.

Chủ dự án ký ngoài máy khách: `bash scripts/ntl-release-feed.sh THƯ_MỤC_RIÊNG GÓI.tar.gz BINARY_ĐÃ_KIỂM KHÓA_KÝ`. Chỉ chuyển thư mục phát hành tới máy khách. Đối chiếu khóa công khai Ed25519 qua kênh độc lập trước khi đăng ký. Không dùng khóa trong gói.

```sh
# Nguồn nằm ngoài Git, do chính bạn sở hữu, không cho nhóm hay người khác ghi.
ntl update trust /đường/dẫn/nhà-phát-hành.pub
ntl update feed /đường/dẫn/nguồn-stable
ntl update check
ntl update auto on
bash scripts/ntl-update-timer.sh enable
ntl update status
```

Nếu không có systemd người dùng, kiểm khi mở `ntl go` lúc đến hạn. `ntl update apply` là cài tay. Tắt: `ntl update auto off`, `bash scripts/ntl-update-timer.sh disable` nếu đã tạo timer. Ghim: `ntl update pin`; bỏ ghim: `ntl update pin --clear`. `DEFERRED_BUSY`: đợi tất cả phiên và giao dịch xong. Không dừng tunnel đang phục vụ người khác. `ntl update rollback --yes` chỉ đổi bộ NTL, cần có bản trước. Khi thay bộ, đợi tunnel cũ ngừng rồi mở lại bằng bản mới; nếu ChatGPT yêu cầu thì chọn Refresh tools.

## OpenCode

`ntl opencode-check` kiểm bản standalone bằng dữ liệu mồi. `RESTART_PENDING`: đợi phiên cũ kết thúc rồi mở lại. `INCOMPATIBLE`: không ép mở. Chỉ dùng bản dự phòng riêng khi đúng dữ liệu. Cấu hình `scripts/user-install.py enable-opencode-update` chỉ dành cho bản tự cài được xác minh; khôi phục bằng `scripts/user-install.py restore-opencode-update`. Trình cập nhật chính chủ có thể đổi bản trên đĩa trước khi NTL kiểm. Không thay Brave hay tunnel-client.

Về 0.6.1: làm như dưới đây với binary 0.6.1. Nó đọc được phiên và task do 0.6.2 ghi, nhưng lại dùng chung một task cho Auto và Think của cùng phiên. Gửi hoặc bỏ tệp trong khay trước khi đổi.

Về 0.6.0: đóng OpenCode, `ntl update rollback --yes` hoặc dùng lại binary cũ, rồi `tunnel start` bằng chính bản đó. 0.6.0 đọc được phiên và task do 0.6.1 ghi. Nó không biết khay ghi theo thứ tự mới, nên gửi hoặc bỏ tệp trong khay trước khi đổi.
