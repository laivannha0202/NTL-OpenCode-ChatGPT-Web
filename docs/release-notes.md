# ntl 0.6.7 (V6.2.2), Linux x86_64

Mở `opencode`, gõ riêng `/ntl-auto` rồi Enter. Chỉ nhập yêu cầu sau khi thấy **GPT Web Free Auto**. Thoát Auto trở về phiên thường, không còn rào NTL.

`ntl settings auto_only on` chỉ cho phép Auto trong hồ sơ hiện tại, kể cả khi phiên trước từng chọn Think. Mở bằng `ntl-oc`.

Auto: khi thẻ điều phối yêu cầu mở chat mới, chỉ chat đích cùng tài khoản mới được xác nhận mã dùng một lần trong 60 giây để nhận việc qua MCP. Không gửi lại khi mất biên nhận. Nếu host không xác nhận, vẫn chờ thẻ theo đường cũ. Không đổi quyền của plugin.

Khi ghép phiên mới, ưu tiên thẻ đang hiển thị trong 5 giây đầu. Thẻ nhận được thông tin ghép qua sự kiện của host ngay cả khi host chưa cập nhật trạng thái toàn cục. Không cần lưu được trạng thái thẻ để bắt đầu nhận việc. Nếu ChatGPT không nạp thẻ, mở đúng chat mới và cuộn tới thẻ; không gửi lại yêu cầu.

Dùng `ntl go auto` để mở OpenCode trong môi trường cách ly. `opencode` thường không có rào này. Think vẫn có trong `/models` nhưng không gửi khi không xác minh được chế độ cho tin đích. Cách dùng: `docs/v6-2-quickstart.vi.md`.

Cần glibc ghi trong `BUILD.json`, git, bubblewrap, OpenCode 2.x và một tài khoản ChatGPT có **Add custom MCP server** và **Tunnel**.

```sh
sha256sum -c SHA256SUMS
tar -xzf ntl-0.6.7-linux-x86_64.tar.gz && cd ntl-0.6.7-linux-x86_64
scripts/demo.sh ./ntl
./ntl --version
```

Dùng không cần cài: chạy `./ntl go` bằng đường dẫn đầy đủ, trong thư mục dự án.

Đợi mọi phiên và lượt cũ kết thúc trước khi chuyển bộ. Nếu ChatGPT chưa thấy công cụ mới, chọn Refresh tools trong plugin NTL. `SHA256SUMS` chỉ phát hiện hỏng tệp, không xác thực người ký. Đặt cạnh bản cũ và quay lại: `docs/update.vi.md`.

Danh sách thay đổi nằm trong `CHANGELOG.md` của gói.
