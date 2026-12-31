# Kiểm tra trên máy, không GitHub Actions

Từ V6.2, repo không có workflow nào. GitHub chỉ giữ mã nguồn. Mọi kiểm tra chạy trên máy Linux của bạn, không cần đăng nhập GitHub hay ChatGPT, không gửi yêu cầu nào.

```sh
scripts/ci-local.sh prepare        # một lần, và mỗi khi lockfile đổi. Chỉ bước này dùng mạng
scripts/verify.sh quick            # sau mỗi lần sửa
TUNNEL_CLIENT=/đường/dẫn/tunnel-client OLD_NTL=/đường/dẫn/ntl-cũ scripts/ci-local.sh    # đủ, từ clone sạch của HEAD
```

`ci-local.sh` chạy trong không gian mạng chỉ có loopback. Kết quả từng ca, log và gói nằm ở `~/.cache/ntl-ci/<sha>`.

## Bước của workflow cũ và lệnh thay thế

| Workflow cũ | Bước | Nay chạy bằng |
| --- | --- | --- |
| CI, rust | `cargo fmt --check`, `clippy -D warnings`, `cargo test` | `scripts/verify.sh quick` |
| CI, rust | cài bubblewrap, nới AppArmor bằng `sudo` | Bỏ. Máy phải có sẵn bubblewrap. Không lệnh nào ở đây dùng `sudo` |
| CI, msrv | `cargo +1.89.0 check` | bước `msrv` của `ci-local.sh` |
| CI, opencode | build release, kiểm kiểu plugin, `opencode_test`, `tunnel_test` | `scripts/verify.sh` |
| Chưa từng có trong CI | `web_test` Auto và Think, `browser_test`, `dashboard_test` | `scripts/verify.sh` |
| CI, report | bộ chấm báo cáo V3 đến V5.2, quét bí mật | `scripts/verify.sh`, thêm V6 và V6.1 |
| CI, package | `package-linux.sh`, `package_test.sh` | bước `package`, `package_test` của `ci-local.sh` |
| CI, package và Release | tải artifact lên GitHub, tạo GitHub Release theo tag | Bỏ. Gói và `SHA256SUMS` nằm trong thư mục kết quả |
| CI, all | gom kết quả, việc bị bỏ qua là hỏng | `scripts/cases.py total` |

`scripts/check_no_actions.py` báo lỗi nếu có workflow quay lại trong cây, index, HEAD hoặc gói.

## Cách tính kết quả

Mỗi ca ghi tên của nó vào một sổ. Chữ `PASS` trong log không được tính. Với Rust, tên từng test được đối chiếu với `cargo test -- --list`. Thiếu nhóm, ít ca hơn mức đã ghi trong `scripts/cases.py`, một ca bị bỏ qua hay mã thoát khác 0 đều làm cả lần chạy hỏng.
