# Changelog

## 0.6.4 (V6.2.2, chưa phát hành)

- Cài độc lập, giữ launcher theo bản active, không cần gói cũ khi cài mới.
- Kiểm riêng Auto và Think, từ chối Think trước khi chiếm khay nếu không có bằng chứng theo tin.
- Đọc trạng thái OpenCode không mở server, tạo lại báo cáo từ dữ liệu trong Git.

## 0.6.3 (V6.2.1, chưa phát hành)

- `ntl go` kiểm OpenCode trên loopback trước khi mở. Dùng `ntl opencode-check` để chẩn đoán riêng và `ntl update status` để kiểm nguồn bộ NTL.
- Tách ghép thẻ khỏi yêu cầu, không gửi Think thiếu xác minh từng tin. Không còn hiện số ngày từ năm 1970 khi chưa thấy thẻ.
- Phân biệt đã trả ảnh trang, vùng cắt và lớp chữ PDF. Ghi nhận lượt, tránh giao lại công việc khi mất kết nối. Kiểm cả chỉ mục và bản vá trước khi đưa vào cây chính.

## 0.6.2 (chưa phát hành)

Nâng từ 0.6.x: đóng OpenCode, `ntl tunnel start` bằng bản mới. Không cần Refresh tools.

### Thêm

- `ntl go`, `ntl go auto` và `ntl go think` đều có cả hai chế độ trong `/models`, đổi qua lại trong cùng cửa sổ. Tên chế độ chỉ quyết định chế độ được chọn sẵn, kể cả khi mở lại phiên cũ.
- `ntl go` ở repo chưa dùng lần nào mở ngay bằng chế độ đã xác nhận.
- `/ntl-files use` gửi tệp trong khay cho chế độ đang chọn.
- `ntl modes` và trang quản trị ghi riêng nguồn xác nhận chế độ của từng đoạn chat.
- OpenCode báo khi việc đang làm dựa trên commit cũ.

### Thay đổi

- Auto và Think của một phiên có task, worktree, lịch sử và bản vá riêng. `/ntl-report`, `/ntl-status`, `/ntl-take` theo chế độ đang chọn.
- Repo mới: một lần đồng ý lúc đầu cho phép ChatGPT tự sửa trong worktree. Muốn duyệt từng bản vá: `ntl init --write ask`.
- `/ntl-take` chạy lại test trên bản ghép khi cây chính đã đổi.
- Không còn GitHub Actions. Kiểm tra và đóng gói chạy trên máy: `scripts/ci-local.sh`.

### Sửa

- Brave đã đóng: chỉ mở đoạn chat cần dùng, không kéo theo mọi cửa sổ cũ khi đã có một đoạn chat được lưu. Yêu cầu đầu ở phiên mới không còn chờ 40 giây vào một thẻ đã chết.
- Tunnel vừa bật lại: `ntl` chờ thẻ đang mở lên tiếng thay vì thay cửa sổ của nó, và không đóng cửa sổ đang cầm yêu cầu.
- OpenCode chết sau khi đoạn chat đã nhận yêu cầu, rồi gửi lại đúng yêu cầu đó: `ntl` chờ câu trả lời cũ, không gửi tin thứ hai.
- ChatGPT gỡ một thẻ cũ đúng lúc nó cầm yêu cầu: OpenCode báo sau 20 giây và ghi DELIVERY_UNKNOWN sau 130 giây, thay vì im tới hết hạn. Thẻ mới nhất giữ quyền nhận lâu hơn.
- Hủy giữa lượt không còn khóa đoạn chat vô hạn. Sau 5 phút không ai báo, yêu cầu kế tiếp được đưa vào; ChatGPT còn bận thì nó tự từ chối.
- Một đoạn chat không trở lại được không còn chặn việc mở lại đoạn chat khác của cùng dự án.
- Chế độ hết hạn xác nhận giữa phiên bị chặn ở câu kế tiếp, thay vì vẫn gửi.
- Tệp chọn cho chế độ này không tự đi sang chế độ kia.
- Thời gian của một việc được tính từ lúc gửi tới lúc có câu trả lời, kể cả khi OpenCode nối lại.

## 0.6.1 (chưa phát hành)

Nâng từ 0.6.0: đóng OpenCode, `ntl tunnel start` bằng bản mới. Không cần Refresh tools.

### Thêm

- Repo mới ở Auto chạy ngay, không phải ghép: một thẻ NTL đang mở gửi yêu cầu vào một đoạn chat mới. Brave đã đóng thì `ntl` mở lại nó trước.
- `/ntl-paste` và `/ntl-files`: đưa ảnh vào khay, xem thứ tự, bỏ tệp ngay trong OpenCode.
- OpenCode hiện từng giai đoạn của yêu cầu và số tệp ChatGPT đã mở. Tệp nó không mở được nêu tên.
- `/ntl-report` có câu trả lời của ChatGPT, kể cả khi nó về lúc OpenCode đã tắt.
- Tài liệu `references/` của skill đọc được khi cần.

### Thay đổi

- Trang quản trị: mở bằng địa chỉ thường, rồi gõ số trên trang vào `ntl dashboard allow`. Không còn mã trong liên kết.
- Lời của `ntl` và lời của ChatGPT tách riêng. Thiếu lời ChatGPT thì ghi `REPLY_MISSING`.
- Việc đang tiến triển không bị cắt sau 15 phút, tối đa 60 phút.
- Brave bị đóng được mở lại ngay, không chờ.

### Sửa

- Tệp dán thẳng và tệp trong khay dùng chung một giới hạn, tính theo cỡ tệp gốc.
- Tệp trong khay không còn mất khi yêu cầu bị từ chối, đầy đĩa hay máy sập.
- OpenCode tự thử lại không tạo lượt thứ hai.
- Hủy một yêu cầu không còn làm mất câu trả lời trước đó.
- Lượt của một OpenCode đã bị giết không còn giữ tunnel ở bản `ntl` cũ. `ntl` cũng nói rõ khi tunnel chạy bản khác.
- PDF chỉ có hình không còn kèm một tệp chữ rỗng.

## 0.6.0 (chưa phát hành)

Nâng từ 0.5.x: `ntl tunnel start` bằng bản mới, rồi **Refresh tools** ở plugin `ntl` trong ChatGPT.

### Thêm

- Ghép đoạn chat mới chỉ còn một thao tác ở Auto, hai ở Think: `ntl` mở cửa sổ ChatGPT với dòng ghép đã điền sẵn. `/ntl-pair` ghép lại ngay khi đoạn chat cũ đã mất, `/ntl-chat` nhớ địa chỉ của nó.
- `ntl go` dùng được ở repo mới: cho xem phạm vi chia sẻ, đề xuất test từ manifest rồi hỏi. `--dry-run` chỉ cho xem.
- Gửi ảnh PNG, JPEG, WebP và PDF từ OpenCode. `ntl attach` cho terminal không chuyển Ctrl+V.
- `ntl take` và `/ntl-take` đưa bản vá đã đạt test vào cây chính, đúng diff bạn đã xem.
- 11 skill có sẵn, và `ntl skills` để cài thêm, bật, tắt, nâng cấp, quay lại.
- ChatGPT nêu kế hoạch trước khi sửa, và OpenCode hiện nó.
- `ntl profile`: nhiều tài khoản tách biệt. Khóa tunnel cất được trong keyring.
- `ntl dashboard`: trang quản trị trên 127.0.0.1.
- `ntl update`: đặt bản mới cạnh bản cũ, đổi và quay lại.
- `ntl improve`: số đo cục bộ và bản sao an toàn để dùng `ntl` sửa chính nó.
- `ntl settings`: số yêu cầu cùng lúc, tự mở cửa sổ, đóng cửa sổ khi thoát, số đo.

### Thay đổi

- Tối đa 2 yêu cầu của một hồ sơ ở ChatGPT cùng lúc. Yêu cầu sau xếp hàng.
- Đoạn chat đã lưu mở trong cửa sổ riêng. Các thẻ cũ không còn bị mở lại cùng nó.
- Yêu cầu tiếp theo trong đoạn chat còn mở không chép lại các yêu cầu trước.
- `search_text` nhanh hơn khoảng bốn lần trên repo lớn. `find_symbol` tìm nơi định nghĩa và nơi dùng.

### Sửa

- Thẻ NTL không còn tắt khi cửa sổ bị thu nhỏ, và đoạn chat dài mở lại không phải cuộn tới thẻ.
- Không mở được cửa sổ ChatGPT thì OpenCode nói lý do. Trước đây nó im lặng.
- Sau khi máy thức dậy, tunnel đã điếc được thay ngay thay vì sau 100 giây.
- Hủy một câu hỏi tiếp theo không còn làm task đã xong thành tạm dừng.
- Bản vá đưa mã về trạng thái đã đỏ trước đó làm task dừng, không lặp tới hết số vòng.
- Hỏi tiếp trên mã đang xanh: ChatGPT chạy test trước rồi vẫn sửa được. Trước đây test xanh khóa task và bản vá mới bị từ chối.
- ChatGPT chép sai mã của lượt thì được báo để nộp lại, không còn mất câu trả lời. Mã đã sửa xong mà câu trả lời không về thì OpenCode kết thúc lượt bằng kết quả ghi trên máy.
- Hỏi tiếp kèm câu trả lời ngay trước, nên "câu vừa rồi" không còn bị hiểu là câu cũ hơn.
- Yêu cầu có ảnh không còn dừng ở `IMAGE_UNSUPPORTED` khi ảnh xem được.
- Đoạn chat mới ghép chờ 25 giây rồi mới gửi yêu cầu đầu tiên, vì ChatGPT từ chối tin khi còn đang viết.

## 0.5.2 (chưa phát hành)

### Thêm

- `ntl go auto`, `ntl go think`: mở lại đúng phiên đã ghép với ChatGPT của repo này và gõ được ngay, không dán mã. `ntl go` dùng lại chế độ vừa dùng thành công. `--new` mở phiên sạch, `--pick` và `--session` chọn phiên khác.
- Thẻ đang mở thì `ntl go` không mở thêm cửa sổ nào. Thẻ vắng thì nó mở lại cửa sổ với các thẻ lần trước, rồi tới đoạn chat bạn đã lưu bằng `ntl go auto --save-chat`.
- OpenCode hiện tiến độ của lượt: đang nối lại, chờ thẻ, cần duyệt, đang sửa, đang test. Dưới câu trả lời có tệp đã đổi, kết quả test, đường dẫn diff và bản vá còn ở worktree hay đã vào cây chính.

### Thay đổi

- Mất thẻ không còn sinh mã mới ngay. OpenCode chờ, chỉ cách mở lại đoạn chat, và chỉ xin ghép lại sau 2 phút.
- Mã mở thẻ dùng được một lần, trong 25 phút.
- Phiên mới trong TUI nói rõ nó không nối với phiên đã ghép, và chỉ lệnh để quay lại phiên đó.
- `ntl tunnel start` thay tunnel do một bản `ntl` khác để lại, trừ khi đang có yêu cầu chạy qua nó.

### Sửa

- `scripts/live_web.py` có thể chọn thẻ của repo khác, thẻ thử hoặc phiên vừa hủy khi có nhiều phiên cùng chế độ. Nay nó chỉ nhận đúng repo và chế độ, và dừng lại khi có nhiều hơn một.
- Đoạn chat Think mới ghép không còn từ chối yêu cầu đầu tiên chỉ vì ChatGPT đang viết nốt. Thẻ chờ 12 giây rồi mới nhận.
- Cửa sổ ChatGPT của `ntl` được giữ hoạt động khi bị cửa sổ khác che. Thu nhỏ cửa sổ thì thẻ NTL vẫn tắt sau khoảng 5 phút.
- Hủy ở OpenCode khi thẻ đang hiện nút Gửi không còn làm thẻ kẹt ở nút đó. Cần bấm **Refresh** ở plugin sau khi nâng cấp.
- Ma trận V5.1 ghi Think 0 lần bấm mỗi lượt. Đúng ra lượt đầu phải bấm một lần.

## 0.5.1 (chưa phát hành)

### Sửa

- Lời xác nhận chế độ gắn với đúng một lượt và hết hạn sau 7 ngày. Trước đây lượt mới dùng lại lời xác nhận cũ mãi mãi.
- Đổi tài khoản, đổi tunnel hoặc `ntl browser forget` làm các chế độ đã xác nhận rời khỏi `/models`.
- Mất kết nối giữa lúc gửi được báo là `DELIVERY_UNKNOWN` và không gửi lại. Trước đây thẻ coi là bị từ chối và cho gửi lần nữa.
- Hủy đúng lúc đang ghi bản vá không còn bị bỏ qua. Thoát hay mất OpenCode giữa lượt cũng hủy lượt đó và dừng test.
- Sau khi hủy, đoạn chat có thể còn bận không nhận yêu cầu mới cho tới khi bạn báo ChatGPT đã dừng.
- `ntl tunnel start` chỉ báo xong khi OpenAI đã nhận khóa, và nói rõ lỗi 401, 403, 404. Hai khóa dán dính liền bị từ chối.
- Mở lại đoạn chat cũ thì thẻ NTL tự nối lại. Trước đây nó đứng im. Cần bấm **Refresh** ở plugin sau khi nâng cấp.
- Sau khi máy ngủ hoặc đổi mạng, `ntl open --web` tự thay tunnel không còn nghe được OpenAI. `ntl tunnel status` có `stalled`.
- OpenCode không còn hiện bảng mức suy luận low, medium, high sau khi chọn GPT Web.

### Thêm

- Nhiều phiên làm việc song song trong cùng một dự án, mỗi phiên một task và một worktree. `/ntl-report` ghi `CONFLICT` khi cùng một tệp bị sửa ở hai nơi.
- `ntl tunnel status` có `polled_at` và `openai_answers`.
- `scripts/nhap-khoa.sh` và `scripts/live_web.py` để nhập khóa và thử thật trên repo mồi.

## 0.5.0 (chưa phát hành)

Bản xem trước. `ntl open --web` chưa được thử với ChatGPT thật.

### Thêm

- `ntl setup` mở cửa sổ trình duyệt riêng để bạn tự đăng nhập ChatGPT. `ntl browser status`, `open`, `close`, `forget` quản lý nó.
- `ntl open --web` gửi yêu cầu gõ ở OpenCode vào đoạn chat của bạn và đưa câu trả lời về đúng phiên. OpenCode vẫn không có mạng ngoài.
- Một chế độ chỉ vào `/models` sau một lượt thật và sau khi bạn xác nhận bằng `ntl modes --trial … --saw …`. `--trial` cho phép thử trước.
- `ntl tunnel setup`, `start`, `stop`, `status`, `forget`. Khóa nhập ẩn và chỉ nằm trong một tệp riêng.
- `ntl mcp serve --web` phục vụ mọi dự án đang mở bằng `--web`, nên một tunnel là đủ.

### Thay đổi

- `/ntl-modes` và `ntl doctor` nêu riêng từng chế độ còn thiếu bằng chứng gì và cách thử.
- `ntl uninstall --purge` dừng tunnel và xóa khóa của nó. Đăng nhập trình duyệt được giữ lại.

## 0.4.0 (chưa phát hành)

Bản xem trước. Vẫn không có model ChatGPT Web trong `/models`.

### Thay đổi cách dùng

- `ntl open --chatgpt` cần thêm `--credits-off`: bạn xác nhận đã tắt việc ứng dụng khác dùng credit. Nó chỉ mở khi profile có đúng một đăng nhập ChatGPT.
- Đăng nhập và đăng xuất chuyển sang `ntl auth login`, `ntl auth status`, `ntl auth logout`. `/connect` bị khóa trong phiên `--chatgpt`.
- `ntl doctor --live --attest-free` cần mã do `ntl doctor --live` in ra. Xác nhận hết hiệu lực cùng lượt MCP, tối đa 30 phút. Xác nhận từ bản 0.3 không còn giá trị.
- Prompt MCP bắt đầu bằng `ping` với mã riêng của lượt.
- `ntl cost` không còn ghi số 0. Nó báo cách ly đã dựng, vì `ntl` không đo được yêu cầu.

### Thêm

- `ntl` tự chọn tệp theo tên hàm, lỗi biên dịch, stack trace, import, nơi gọi và test. Mỗi tệp có lý do. `ntl pack --dry-run` xem trước.
- Tệp dài chỉ gửi đoạn liên quan. `ntl more` và `/ntl-more` gửi thêm tệp hoặc dòng.
- `/ntl-status` tự cập nhật từng bước trong lúc ChatGPT làm việc qua MCP.
- `/ntl-modes` tách ba chiều: mở lượt, gọi MCP, câu trả lời.
- `ntl probe revoke` thu hồi lượt xác minh.
- `search_text` có `offset` để xem trang tiếp.

### Sửa

- Danh sách đăng nhập có dạng lạ bị coi là chưa đăng nhập, nên `ntl open --chatgpt` vẫn mở.
- Khóa của nhà cung cấp khác trong profile ChatGPT không bị phát hiện, vì OpenCode giấu nó khi policy cấm kết nối.
- Lệnh gỡ API key mà `ntl` hướng dẫn lại bị chính `ntl` chặn.
- `ntl doctor` ghép công cụ từ nhiều task thành một lượt WEB_MCP.
- Xác nhận tài khoản Free không bao giờ hết hạn.
- `ntl cost` giữ kết quả cũ khi lần mở sau bị từ chối.
- Tạo task và chạy test trên repo lớn nhanh hơn, nhờ checkout và chép tệp song song.

## 0.3.0 (chưa phát hành)

Bản xem trước. Chỉ gồm MANUAL và WEB_MCP. Không có model ChatGPT Web trong `/models`.

### Thay đổi cách dùng

- `ntl open` dùng profile OpenCode riêng và không có mạng ngoài loopback. Cấu hình, đăng nhập và lịch sử OpenCode của bạn không hiện ở đó. Cần bubblewrap.
- `ntl open` từ chối `--server` và các lệnh con quản lý dịch vụ dùng chung.
- Từ gói thứ hai, tệp không đổi không được gửi lại. Hãy dán vào cùng đoạn chat.
- Token MCP hết hạn sau một giờ hoặc 300 lần gọi. Trước đây nó sống bằng task, tối đa bốn giờ.
- `ntl doctor --live` chỉ báo WEB_MCP khi bạn xác nhận nguồn gọi và đã thấy đủ đọc, ghi, test. Trước đây một lần `ping` từ bất kỳ client nào cũng đủ.

### Thêm

- `ntl follow` và `/ntl-follow`: hỏi hoặc sửa tiếp trên task đã xong, kèm dòng đã đổi và kết quả test thật.
- `ntl modes` và `/ntl-modes`: trạng thái Auto và Think, lựa chọn riêng theo phiên. Chế độ bạn báo thiếu bị từ chối, không tự đổi.
- `ntl cost`: bằng chứng chi phí của lần `ntl open` gần nhất.
- `ntl probe`: repo mồi để thử MCP từ ChatGPT thật.
- `ntl init --auto-path`: giới hạn nơi bản vá MCP được tự áp dụng.
- Hủy một yêu cầu MCP dừng đúng test đang chạy, không hủy cả task. Client biến mất thì test cũng dừng.

### Sửa

- `ntl open --chatgpt` dùng API key đã lưu trong OpenCode, nên có thể phát sinh phí. Nay nó dùng kho đăng nhập riêng và không mở nếu ở đó có API key.
- Hai phiên OpenCode trong cùng dự án dùng lẫn chế độ của nhau.
- `ntl report` giữ chế độ xác nhận của lượt trước cho lượt sau.
- Quét bí mật chậm trên tệp có chữ tiếng Việt.

## 0.1.0

Bản đầu, commit `2b95c62`.
