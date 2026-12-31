# Hồ sơ tài khoản

Mỗi hồ sơ là một tài khoản ChatGPT do bạn tự đăng nhập, với trình duyệt, tunnel, khóa, phiên, bằng chứng chế độ và danh sách dự án riêng. Binary và skill dùng chung.

```sh
ntl profile list
ntl profile add "Tài khoản phụ"
ntl profile use "Tài khoản phụ" --dry-run     # xem điều gì sẽ xảy ra
ntl profile use "Tài khoản phụ"
ntl profile rename "Tài khoản phụ" "Việc riêng"
ntl profile remove "Việc riêng"               # xóa hẳn, có hỏi
```

- `ntl` không bao giờ tự đổi hồ sơ, kể cả khi hết hạn mức.
- Đang có lượt chạy thì `use` dừng ở `BUSY`. Thêm `--cancel-running` để hủy lượt đó trước.
- Tunnel của hồ sơ cũ bị ngắt, trừ khi thêm `--keep-tunnel`. `next` cho biết hồ sơ mới còn thiếu gì.
- Lịch sử, khóa và quyền dự án không được chép sang hồ sơ khác.
- Từ 0.5.x: dữ liệu cũ là hồ sơ `default` và nằm nguyên chỗ cũ. `ntl profile migrate --dry-run` cho xem trước.

Đã kiểm bằng hồ sơ giả A → B → A: phiên, khóa, bằng chứng và quyền dự án không lẫn. Chưa thử với hai tài khoản ChatGPT thật.

## Khóa

Mặc định khóa nằm trong một tệp 0600: chương trình khác chạy bằng user của bạn vẫn đọc được. `ntl tunnel setup tunnel_… --store keyring` cất nó trong keyring của desktop. Lúc tunnel chạy vẫn có một tệp tạm trong bộ nhớ, vì tunnel-client chỉ nhận khóa qua tệp.
