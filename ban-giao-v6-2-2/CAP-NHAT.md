# Kích hoạt và quay lui

Đọc `status.json`, `candidate.json`, `guard.json` và `ci-local.json` cạnh tệp này. Kiểm nguồn khác với tự nâng cấp. Không có sự kiện tải/cài thật từ Internet.

| Phần | Trạng thái, nguồn và khi có hiệu lực |
|---|---|
| OpenCode | `~/.opencode/bin/opencode` 2.7.0; server dùng riêng do launcher mở, không khẳng định phiên chung đã nạp cấu hình. Không thay update global. Quyền cập nhật thuộc OpenCode. Kiểm lại `./ntl opencode-check` từ thư mục giải nén khi binary đổi. Nếu không tương thích: ngừng gửi, xem `./ntl opencode-status`, không hạ cấp hệ thống. |
| Rust NTL | 0.6.4 trong gói cục bộ, không phải release đã ký. Chưa có `current` hoặc `previous` để chuyển. Không có trigger cập nhật tự động hay khóa tin cậy. |
| Plugin OpenCode | Mã nhúng cùng bản Rust; lock SDK 2.6.7. Provider chỉ trong phiên có guard. Không cài plugin global, không trông chờ OpenCode tự nâng cấp nó. |
| MCP App | Phải nạp đúng bộ sau khi chuyển tunnel. Tunnel-client 0.0.23 đang chạy bản MCP 0.6.2 mượn, không đổi. Chỉ Refresh tools nếu host yêu cầu sau chuyển. Không có cơ chế tự nâng Brave hay tunnel-client. |

## Chỉ sau khi Auto thật đạt và không còn tunnel, phiên hoặc giao dịch dở

Không chạy script chờ của V6.2.1. Đã dừng riêng bộ chờ `ntl-activate-063.service`, không xóa dữ liệu 0.6.2/0.6.3. Chưa đổi cấu hình cá nhân, không có backup cấu hình mới cần khôi phục. `~/.local/bin` và `~/.config/opencode` đang cho nhóm ghi (0775). Trình cài từ chối thư mục không an toàn; chủ máy cần rà quyền ghi của nhóm trước khi cài. Không tự đổi quyền. Không dùng sudo.

Từ thư mục bàn giao, các lệnh **có điều kiện**, không phải trạng thái đã kích hoạt:

```sh
p="$PWD/ntl-0.6.4-linux-x86_64"
"$p/ntl" install --dry-run
# Chỉ tiếp tục khi hết CONFLICT và đã nghiệm thu đúng hash, máy rảnh:
sha256sum -c SHA256SUMS && "$p/scripts/install-bundle.py" "$p.tar.gz" --local-sha256 "$(awk '/tar.gz$/{print $1}' SHA256SUMS)" --activate
```

`--local-sha256` chỉ dành cho bản đã build và kiểm trên chính máy này, checksum cạnh gói không thay chữ ký. Mở shell mới, kiểm `type -a ntl ntl-oc opencode`, `ntl --version`, `ntl doctor`, `ntl opencode-check`, `ntl modes`, `ntl tunnel status`, `ntl update status`. Sau đó mới dùng `ntl go auto` hoặc `ntl-oc` từ repo được phép. Khi mở desktop chọn **OpenCode NTL**. Không dùng lệnh `opencode` thường để thử provider này.

- Nếu không chuyển `current`, không cần rollback, không dựng `previous` giả. Tiếp tục dùng bản cũ của chủ phiên. Nếu chỉ dọn ứng viên đã stage khi không còn ai dùng: chạy `./ntl update list` rồi `./ntl update remove 0.6.4` từ thư mục giải nén. Không xóa hồ sơ hay sổ lượt.
- Sau một lần nâng đã có `previous` xác minh: khi rảnh `ntl update list`, `ntl update rollback --yes`, mở lại phiên và kiểm version. Không chạy lệnh rollback nếu chưa có bản trước hợp lệ. Gỡ launcher/plugin thuộc NTL: `ntl uninstall --dry-run`, `ntl uninstall`; không dùng `--purge`. Không phục hồi chồng JSONC đã sửa.
- `ntl update status`, `ntl update check`, `ntl update pin` (ghim bản đang active), `ntl update pin --clear`, `ntl update auto off`, `ntl update auto on`, `ntl update apply`. Auto chỉ sau khi có nguồn thật, quyền, bản quay lại và trigger hợp lệ. Không bật giúp người dùng trong đợt này.
- Nguồn thực còn thiếu: chủ dự án ký ở máy phát hành bằng `scripts/ntl-release-feed.sh` với bốn đối số lần lượt là thư mục feed riêng, gói, binary đã nghiệm thu, khóa ký riêng. Chỉ đăng ký khóa **công khai** SSH Ed25519 đã xác minh độc lập bằng `ntl update trust` kèm đường dẫn tệp; `ntl update feed` kèm đường dẫn thư mục đã ký. `bash scripts/ntl-update-timer.sh enable` hoặc `disable` quản lý timer user, không thay lựa chọn auto. Nguồn cục bộ không phải HTTPS. Không nạp khóa test hoặc chạy bản main chưa ký. Không nhận đã tự nâng cho tới khi đối chiếu lịch sử, hash, current và bản thực sự nạp sau mở lại.
