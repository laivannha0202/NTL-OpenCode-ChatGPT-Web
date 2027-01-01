# ntl 0.6.2, bản xem trước cho Linux x86_64

Gõ một yêu cầu trong OpenCode, ChatGPT Web Free của bạn đọc repo, sửa trong worktree riêng, chạy test, và câu trả lời về ngay tại đó. Auto và Think cùng có trong `/models`, đổi qua lại không phải mở lại. Cách dùng: `docs/v6-2-quickstart.vi.md`.

Cần glibc ghi trong `BUILD.json`, git, bubblewrap, OpenCode 2.x và một tài khoản ChatGPT có **Add custom MCP server** và **Tunnel**.

```sh
sha256sum -c SHA256SUMS
tar -xzf ntl-0.6.2-linux-x86_64.tar.gz && cd ntl-0.6.2-linux-x86_64
scripts/demo.sh ./ntl
./ntl --version
```

Dùng không cần cài: chạy `./ntl go` bằng đường dẫn đầy đủ, trong thư mục dự án.

Nâng từ 0.6.x: đóng OpenCode, `./ntl tunnel start`. Không cần Refresh tools, không phải ghép lại. Gói chưa có chữ ký: `SHA256SUMS` chỉ cho biết tệp không hỏng. Từ 0.5.x thì cần thêm **Refresh tools** ở plugin `ntl`. Đặt cạnh bản cũ và quay lại: `docs/update.vi.md`.

Danh sách thay đổi nằm trong `CHANGELOG.md` của gói.
