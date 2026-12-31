# Tiến độ V6.1

Nhánh `feat/v6-1-opencode`, nền `8482bd8` (V6 trên main). Đã vào `main`, chưa có tag hay bản phát hành.

31 phép đếm chưa có tên trong lần CI V6 (637 = 606 + 31): 21 từ `package_test.log`, 10 từ các script kiểm ở đầu `verify.sh`. Đều là phép thử thật, chỉ thiếu tên nhóm.

| Mục | Đã làm | Test |
| --- | --- | --- |
| ATT-01 | Ngân sách chung theo byte gốc cho tệp trực tiếp và khay | `tests/v61.rs`, `src/attach.rs`. Đỏ trên `8482bd8` |
| ATT-02 | Khay giữ tệp tới khi lượt tồn tại, đối chiếu sau khi sập | như trên, 5 điểm sập, 3 điểm lỗi đĩa |
| P0-02 | REPLY_MISSING, EXPIRED, câu trả lời giữ 7 ngày, khóa chống trùng theo trace | `tests/v61.rs` |
| P0-01 | Repo mới ở Auto chạy không cần ghép; Brave đóng được mở lại | `tests/v61.rs`, thử thật ChatGPT Free |
| P1-02, P1-05 | `/ntl-paste`, `/ntl-files`, giai đoạn, `/ntl-report` có lời GPT | thử thật ChatGPT Free |
| P1-03 | Ghép trình duyệt với terminal bằng số, không bí mật trong URL và argv | `tests/dashboard.rs`, `scripts/dashboard_test.py` |

Đã biết từ thử thật: ChatGPT Free nhận `ui/message` với `target: "new"` từ một thẻ đang mở. Trang ứng dụng toàn cục (`/plugins/<id>/app/…`) đòi Plus nên không dùng.

Đã nghiệm thu bằng ứng viên `d2510a60…` từ commit `3554bfb`. Kết quả từng mục: [v6-1-matrix.md](v6-1-matrix.md).
