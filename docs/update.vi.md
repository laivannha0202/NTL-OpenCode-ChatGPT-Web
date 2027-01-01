# Cập nhật và quay lại

Chưa có dịch vụ phát hành chính thức. `ntl update` chỉ nhận gói có sẵn trên máy và không dùng mạng.

```sh
ntl update check ntl-0.6.2-linux-x86_64.tar.gz
ntl update stage ntl-0.6.2-linux-x86_64.tar.gz --unsigned
ntl update activate 0.6.2 --yes
ntl update list
ntl update rollback --yes
```

- `stage` giải nén cạnh bản cũ, chạy thử, thử chuyển cấu hình trên một bản sao không có khóa. Chưa đổi gì của bạn.
- `activate` chỉ đổi liên kết `~/.local/share/ntl-versions/current`, và từ chối khi còn yêu cầu đang chạy. Nó in ra lệnh để chạy bản đó. `~/.local/bin/ntl`, PATH và plugin của OpenCode thường không bị đụng tới.
- `rollback` quay về bản trước, dữ liệu còn nguyên.
- `SHA256SUMS` nằm cùng chỗ với gói chỉ cho biết gói không hỏng, không cho biết ai làm ra nó. Có khóa của người ký thì `ntl update trust khóa.pub` rồi bỏ `--unsigned`.

Sau khi đổi bản: đóng OpenCode, chạy `ntl tunnel start` bằng bản mới. Giữa các bản 0.6 không cần **Refresh tools**. Đổi giữa 0.5.x và 0.6 thì cần. 0.5.2 đọc được phiên do 0.6 ghi, nhưng chỉ biết thẻ mới nhất của mỗi đoạn chat.

Về 0.6.1: làm như dưới đây với binary 0.6.1. Nó đọc được phiên và task do 0.6.2 ghi, nhưng lại dùng chung một task cho Auto và Think của cùng phiên. Gửi hoặc bỏ tệp trong khay trước khi đổi.

Về 0.6.0: đóng OpenCode, `ntl update rollback --yes` hoặc dùng lại binary cũ, rồi `tunnel start` bằng chính bản đó. 0.6.0 đọc được phiên và task do 0.6.1 ghi. Nó không biết khay ghi theo thứ tự mới, nên gửi hoặc bỏ tệp trong khay trước khi đổi.
