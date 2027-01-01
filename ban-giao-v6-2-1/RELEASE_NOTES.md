# ntl 0.6.3 (V6.2.1), bản xem trước cho Linux x86_64

Dùng `ntl go auto` để mở OpenCode trong môi trường cách ly. `opencode` thường không có rào này. Think vẫn có trong `/models` nhưng không gửi khi không xác minh được chế độ cho tin đích. Cách dùng: `docs/v6-2-quickstart.vi.md`.

Cần glibc ghi trong `BUILD.json`, git, bubblewrap, OpenCode 2.x và một tài khoản ChatGPT có **Add custom MCP server** và **Tunnel**.

```sh
sha256sum -c SHA256SUMS
tar -xzf ntl-0.6.3-linux-x86_64.tar.gz && cd ntl-0.6.3-linux-x86_64
scripts/demo.sh ./ntl
./ntl --version
```

Dùng không cần cài: chạy `./ntl go` bằng đường dẫn đầy đủ, trong thư mục dự án.

Đợi mọi phiên và lượt cũ kết thúc trước khi chuyển bộ. Nếu ChatGPT chưa thấy công cụ mới, chọn Refresh tools trong plugin NTL. `SHA256SUMS` chỉ phát hiện hỏng tệp, không xác thực người ký. Đặt cạnh bản cũ và quay lại: `docs/update.vi.md`.

Danh sách thay đổi nằm trong `CHANGELOG.md` của gói.
