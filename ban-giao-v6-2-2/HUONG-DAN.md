# NTL V6.2.2 / 0.6.4 — STAGED, chưa kích hoạt

Không có ca Web thật đạt. Lệnh ngắn được kiểm dưới đây **chỉ xem trước**, không phải lệnh gửi. Không chạy `opencode` thường để dùng NTL. Không cần OMP để kiểm tra hoặc tiếp tục.

```bash
cd "$HOME/.local/state/ntl-v622/runs/a6714a46afd0f9aba9098476/repo-1" || exit
p="$HOME/Downloads/NTL-OpenCode-ChatGPT-Web/ban-giao-v6-2-2/ntl-0.6.4-linux-x86_64"
"$p/ntl" go auto --dry-run
"$p/ntl" --json tunnel status | jq '{running,ready,other_build,lease}'
```

## Tiếp tục đúng ca R1

1. Tunnel cũ **mượn**, không có quyền tự dừng. Chỉ **chủ phiên** khi chắc chắn không còn việc cần nó, sau khi đối chiếu vẫn là MCP 0.6.2, mới chạy `~/.local/share/ntl-versions/0.6.2/ntl tunnel stop`. Không dừng nếu người khác đang dùng. Không dán khóa. Đảm bảo Brave NTL đã đóng trước ca lạnh.
2. Từ cùng shell đã đặt `p`, khi tunnel cũ đã dừng, chạy `"$p/ntl" tunnel start`. Đây là bước chuyển có điều kiện, **chưa thực hiện** trên máy thật. Nếu cần phục hồi sau khi chuyển, chờ ứng viên rảnh rồi dừng tunnel do mình vừa mở bằng `"$p/ntl" tunnel stop`; dùng lại `~/.local/share/ntl-versions/0.6.2/ntl tunnel start` nếu chủ phiên cần. Không chạy hai bản song song.
3. Kiểm lại bằng lệnh không gửi đã chạy:

```bash
python3 "$p/scripts/live_v622.py" --ntl "$p/ntl" --manifest "$p/../candidate.json" --terminal xfce --mode auto --resume a6714a46afd0f9aba9098476 --dry-run
```

Chỉ khi `READY_FOR_GUARDED_TUI` mới bỏ `--dry-run` **một lần** để thử thật. Lệnh tự chuẩn bị bản sao sạch của mồi, cấp quyền đúng repo tổng hợp, mở XFCE trên màn hình thử, dán ảnh có mã ngẫu nhiên và gửi yêu cầu. Không tự gửi lại nếu chưa rõ biên nhận. Nếu vẫn bị chặn, xem `python3 "$p/scripts/live_v622.py" --status` và ID mới nhất. Giữ sổ giới hạn 20 tin, riêng PDF a/b/c một lần Auto, c một lần Think. Không xóa sổ. Không dùng script lịch sử để thử ngoài ngân sách.

Ảnh minh họa: `truoc-390.png`, không phải ảnh riêng. Câu thử nếu dùng thủ công sau nghiệm thu, **không đồng thời chạy harness**: “Dựa vào ảnh, sửa menu bị tràn ở chiều rộng 390 px. Giữ nguyên nội dung và giao diện desktop. Xác định đúng component, thêm test tái hiện, sửa trong worktree, chạy lại test rồi báo diff và phần chưa kiểm được.” Xem `/ntl-report`, đọc tệp diff chỉ ra trong kết quả, chỉ `/ntl-take` sau khi duyệt, thoát `/exit`. Chưa có diff sửa giao diện thật để áp.

## Bằng chứng

- `ci-local.json`, `cases.jsonl`: 1.008 PASS offline, 0 lỗi/bỏ qua/thiếu; gồm 196 Rust, 28 terminal, 28 package. `scripts/ci-local.sh`, HOME/XDG tạm, clone sạch, bwrap, khóa giả. MSRV 1.89, fmt, clippy -D warnings, locked Cargo, plugin, dashboard, mock Web trên OpenCode thật. Chạy lại từ Git với `NTL_CI_OUT` mới, cache đã chuẩn bị (`scripts/ci-local.sh prepare` nếu cần mạng), `OLD_NTL` chỉ định binary cũ. Kiểm secrets từ aa527d2, không phải toàn bộ lịch sử. Không workflow; API đọc Actions disabled. Không push.
- Baseline Git 1b822c4: 193/193 Rust trên máy này, không tái hiện 103 lỗi môi trường khác, nguyên nhân bên đó UNKNOWN. Hai thứ tự cài xung đột và phụ thuộc gói 0.6.2/JSON ngoài checkout đã tái hiện. FIX-01…04 có test offline. CI trung gian phát hiện đếm nhầm request nền, focus Ctrl+V và thư mục plugin rỗng sau gỡ; đã sửa và chạy lại từ clone sạch. Không tính dồn các lần chạy.
- `guard.json`: probe dương 2 request, 3 request nghiệp vụ tới NTL giả và 3 request phụ cục bộ, 0 đến bẫy sau bảo vệ. `trap.json`: 8 đối chứng 55 request, 0 tới bẫy khi bảo vệ. Đây là phạm vi kiểm localhost của probe và cấu hình giả, không phải hóa đơn hay toàn bộ kết nối. Phí OMP, Codex, tunnel, quota và phí tài khoản UNKNOWN. Không mở đường trả lời thay thế.
- `auto.jsonl`, `dry-*.json*`, `tunnel.json`: Free do người dùng xác nhận trước đó, không xác minh trực tiếp login hôm nay. Brave NTL đóng; có thẻ đã lưu có khả năng khởi tạo, chưa chứng minh ghép. Không yêu cầu mở Brave, không có số đo thao tác/tab cho hành trình thật. Auto chỉ yêu cầu mặc định, backend UNKNOWN. Think thiếu bằng chứng theo tin nên dừng, không yêu cầu nhấn toggle vô ích. `doctor` báo plugin global không xác minh được, project mới chưa cấp quyền, native và Web bị chặn. Probe plugin riêng biệt đạt không xóa các cảnh báo đó.
- XFCE 1.1.3, VS Code 1.151.1 trong Xephyr: Ctrl+V hai bitmap theo thứ tự ở Auto, Think dừng trước lượt, `/ntl-paste`, `/models` native không có NTL. Không phải dán bằng tay trên desktop chính. Kéo thả thật, PDF Web, hai tài khoản thật, gián đoạn vật lý, khóa và suspend thật, tab ẩn 11 phút, tự chữa tự nhiên và đổi mode Web chưa nghiệm thu. Bốn sleep target masked, không đổi. `pdf-plan.json` cố định từ trước, hash ba mẫu khớp. Không chấm 0/3 khi chưa gửi. Không suy test phục hồi offline thành kết quả thật.
- `ui-before.json`: test mồi đỏ 2/3, tràn 842 px ở 390, chưa có ảnh sau. `ma-tran.md` và `bao-cao.json`: 53 ID, null là chưa đo. Dựng lại bằng `python3 "$p/scripts/report_v622.py" "$p/.."`. `CAP-NHAT.md` ghi điều kiện cài và quay lui. Gói cần glibc 2.39, Git, bubblewrap, Python 3.11+, tar; nghiệm thu còn cần OpenCode, X11, Xephyr, xclip, Pillow, Poppler, trình duyệt và tunnel cho Web.

Bằng chứng ở thư mục bàn giao ngoài checkout. Log nội bộ và trạng thái tiếp tục: `~/.local/state/ntl-v622/status`; không công bố log thô. Không di chuyển repo mồi trước khi resume.
