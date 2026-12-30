# ntl 0.4.0, bản xem trước cho Linux x86_64

**Không có GPT Web Free Auto hay Think trong `/models`.** Chưa có đường chính thức nào đã kiểm chứng để OpenCode mở lượt trên chatgpt.com. Bản này gồm:

- MANUAL: dán gói vào ChatGPT Web, chép câu trả lời về, `ntl` vá trong worktree riêng và chạy test thật.
- WEB_MCP: đủ chuỗi với tunnel-client thật và control plane giả. Chưa thử với ChatGPT hay tunnel thật.

Chưa thử với tài khoản ChatGPT Free nào.

Cần glibc ghi trong `BUILD.json`, git và bubblewrap. Kiểm tra trước khi dùng:

```sh
sha256sum -c SHA256SUMS
tar -xzf ntl-0.4.0-linux-x86_64.tar.gz && cd ntl-0.4.0-linux-x86_64
scripts/demo.sh ./ntl
./ntl install
```

Nâng từ 0.3.0: chạy `./ntl install`. Task cũ dùng tiếp được. Xác nhận tài khoản Free phải làm lại.

Danh sách thay đổi nằm trong `CHANGELOG.md` của gói.
