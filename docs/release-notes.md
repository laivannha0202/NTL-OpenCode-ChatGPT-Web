# ntl 0.5.0, bản xem trước cho Linux x86_64

**GPT Web Free Auto và Think chưa có sẵn trong `/models`.** Mỗi chế độ chỉ được thêm sau một lượt thật trên tài khoản của bạn. Bản này gồm:

- `ntl open --web`: gõ một lần trong OpenCode, câu trả lời về đúng phiên. Đã chạy trọn với host giả, chưa thử với ChatGPT thật.
- `ntl setup`, `ntl browser`, `ntl tunnel`: cửa sổ đăng nhập riêng và đường nối.
- MANUAL: dán gói vào ChatGPT Web, chép câu trả lời về, `ntl` vá trong worktree riêng và chạy test thật.
- WEB_MCP: đủ chuỗi với tunnel-client thật và control plane giả. Chưa thử với ChatGPT hay tunnel thật.

Với tài khoản Free thật mới chỉ thử mở cửa sổ và đăng nhập. Chưa có lượt chat nào.

Cần glibc ghi trong `BUILD.json`, git và bubblewrap. Kiểm tra trước khi dùng:

```sh
sha256sum -c SHA256SUMS
tar -xzf ntl-0.5.0-linux-x86_64.tar.gz && cd ntl-0.5.0-linux-x86_64
scripts/demo.sh ./ntl
./ntl install
```

Nâng từ 0.4.0 hoặc 0.3.0: chạy `./ntl install`. Task cũ dùng tiếp được.

Danh sách thay đổi nằm trong `CHANGELOG.md` của gói.
