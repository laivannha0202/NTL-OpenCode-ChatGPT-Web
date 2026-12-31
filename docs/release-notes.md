# ntl 0.6.0, bản xem trước cho Linux x86_64

Gõ một yêu cầu trong OpenCode, ChatGPT Web Free của bạn đọc repo, sửa trong worktree riêng, chạy test, và câu trả lời về ngay tại đó. Phần nào đã chạy thật: `docs/v6-matrix.md`.

Cần glibc ghi trong `BUILD.json`, git, bubblewrap, OpenCode 2.x và một tài khoản ChatGPT có **Add custom MCP server** và **Tunnel**.

```sh
sha256sum -c SHA256SUMS
tar -xzf ntl-0.6.0-linux-x86_64.tar.gz && cd ntl-0.6.0-linux-x86_64
scripts/demo.sh ./ntl
./ntl --version
```

Dùng thử không cần cài: chạy `./ntl go auto` trong dự án. Hướng dẫn: `docs/v6-quickstart.vi.md`.

Nâng từ 0.5.x: đóng OpenCode, `./ntl tunnel start`, rồi bấm **Refresh tools** ở plugin `ntl`. Đăng nhập, khóa và phiên dùng tiếp được. Đoạn chat ghép từ 0.5.x chỉ có thẻ ở trên cùng, nên có thể phải cuộn lên một lần hoặc gõ `/ntl-pair`. Đặt cạnh bản cũ và quay lại: `docs/update.vi.md`.

Danh sách thay đổi nằm trong `CHANGELOG.md` của gói.
