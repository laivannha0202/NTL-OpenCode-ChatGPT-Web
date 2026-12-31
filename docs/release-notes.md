# ntl 0.5.2, bản xem trước cho Linux x86_64

**GPT Web Free Auto và Think chưa có sẵn trong `/models`.** Mỗi chế độ chỉ được thêm sau một lượt thật trên tài khoản của bạn. Bản này gồm:

- `ntl open --web`: gõ một lần trong OpenCode, câu trả lời về đúng phiên. Đã chạy trọn với host giả. Phần đã chạy với ChatGPT thật nằm trong `docs/v5-1-matrix.md`.
- `ntl go auto`, `ntl go think`: từ lần thứ hai, mở lại đúng phiên đã ghép và gõ ngay. Đã chạy thật tới đâu: `docs/v5-2-matrix.md`.
- `ntl setup`, `ntl browser`, `ntl tunnel`: cửa sổ đăng nhập riêng và đường nối.
- MANUAL: dán gói vào ChatGPT Web, chép câu trả lời về, `ntl` vá trong worktree riêng và chạy test thật.
- WEB_MCP: đủ chuỗi với tunnel-client thật và control plane giả. Tunnel thật của OpenAI đã nối được.

Cần glibc ghi trong `BUILD.json`, git và bubblewrap. Kiểm tra trước khi dùng:

```sh
sha256sum -c SHA256SUMS
tar -xzf ntl-0.5.2-linux-x86_64.tar.gz && cd ntl-0.5.2-linux-x86_64
scripts/demo.sh ./ntl
./ntl install
```

Nâng từ 0.5.1: đóng OpenCode rồi `./ntl install`. Phiên và đoạn chat đã ghép dùng tiếp được. Quay lại: chạy `ntl install` của bản 0.5.1.

Nâng từ 0.5.0 trở xuống: `ntl tunnel stop`, đóng OpenCode, rồi `./ntl install`. Task cũ dùng tiếp được. Bằng chứng chế độ của 0.5.0 không được dùng lại, và ở chatgpt.com/plugins cần bấm **Refresh**.

Danh sách thay đổi nằm trong `CHANGELOG.md` của gói.
