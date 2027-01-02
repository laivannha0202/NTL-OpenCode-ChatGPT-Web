# Đo tại máy, không có mạng ngoài

`bench-before.json` dùng 0.6.3, `bench-after.json` dùng 0.6.4 giải nén đúng candidate.json. Cùng Dell Precision 7530, i9-8950HK, X11. Không điều chỉnh nguồn hay ép xung. Từ checkout `ntl-v6-2`, dùng lần lượt hai đường dẫn thật:

```bash
for ver in 0.6.3 0.6.4; do
  bwrap --unshare-net --unshare-pid --die-with-parent --dev-bind / / --proc /proc -- python3 scripts/bench.py "$HOME/.local/share/ntl-versions/$ver/ntl" --sizes 3,1000,10000,50000 --idle 3 --out "$(mktemp)"
done
```

p50 trung vị, p95 hạng ceil(0,95 n); đơn vị ms. JSON có n, max, RSS. Lệnh ngắn 20 lần, status 100 lần, lạnh 5 lần; tạo worktree 50k chỉ 5 lần, áp patch 1 lần không suy rộng. `cross.json` đo kiểm lại từ các hàm fixture/Ntl/Mcp của scripts/bench.py, seed 7, 2 thư mục và 2 tiến trình riêng. Mỗi phép gọi bỏ lượt đầu rồi đổi thứ tự hai bản sau từng mẫu, n=40 mỗi bản.

| Tệp | Tìm symbol ấm p95 trước → sau, chạy riêng | Đo xen kẽ trước → sau |
|---:|---:|---:|
|3|7,23 → 11,81|11,57 → 11,74|
|1.000|26,01 → 34,07|28,23 → 26,89|
|10.000|175,86 → 214,36|174,56 → 170,00|
|50.000|700,70 → 464,81|410,85 → 423,07|

Không kết luận tăng tốc ổn định. `list_files` 10k tăng 14,97 → 16,80 ms ở lượt xen kẽ, p50 chỉ 13,29 → 13,65. Tách riêng bằng hai MCP mới, cùng số tệp được phép, n=200, `list-10000.json` p95 16,04 → 16,35, p50 13,36 → 13,28; không duy trì mức >10%. Rust MCP rảnh 8,1–8,3 MiB RSS, CPU 0% trong cửa sổ 3 giây theo tick; 50k đỉnh tìm symbol 95,9 MiB. Không suy ra mức dùng của cả nhóm.

`soak.json` là **MOCK trên debug trung gian**, không phải release cuối. 60,1 phút, 8 phiên/4 repo, 5.204 ID riêng, mất/trùng/lẫn 0, p50 0,99 s, p95 1,58 s; RSS tối đa quan sát 25,9 MiB. 25 lần giết MCP, 25 lần đứng 20 giây, 433 lần tắt OpenCode, 429 lần nộp khi đã tắt. Không phải ngắt Internet, suspend hay khóa máy thật.

Chưa đo đường Web từ Enter tới kết quả, mốc ACK, ghép lạnh, latency sau lưu, RSS/CPU riêng của OpenCode, Brave, tunnel và renderer trong ca đó. Không dùng độ trễ mock thay số đo thật. Đối chiếu `ui-before.json`, `guard.json`, `trap.json`; chi phí ngoài phạm vi bẫy UNKNOWN.
