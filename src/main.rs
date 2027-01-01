mod attach;
mod auth;
mod browser;
mod capability;
mod config;
mod context;
mod dashboard;
mod evidence;
mod guard;
mod improve;
mod index;
mod install;
mod mcp;
mod modes;
mod onboard;
mod patch;
mod policy;
mod probe;
mod profile;
mod relay;
mod resume;
mod runner;
mod select;
mod session;
mod settings;
mod skills;
mod tunnel;
mod update;
mod util;
mod web_host;
mod windows;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use config::{Paths, Project, WebMode, WritePolicy};
use guard::{Access, Profile};
use serde::Deserialize;
use serde_json::{Value, json};
use session::{Channel, StartOptions, Store};
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use util::{NtlError, Res, err, io, now, sha256};

#[derive(Parser)]
#[command(name = "ntl", version, about = "Executor cục bộ cho bản vá từ ChatGPT Web, có plugin lệnh cho OpenCode 2.x")]
struct Cli {
    /// In JSON cho máy đọc
    #[arg(long, global = true)]
    json: bool,
    /// Thư mục dự án (mặc định: thư mục hiện tại)
    #[arg(long, global = true, value_name = "DIR")]
    root: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Kiểm tương thích OpenCode trong hồ sơ tạm, không gửi lên web
    OpencodeCheck,
    /// Đọc kết quả kiểm gần nhất và so với OpenCode trên đĩa, không mở server
    OpencodeStatus,
    #[command(hide = true)]
    OpencodeCompatChild {
        #[arg(last = true)]
        binary: PathBuf,
    },
    #[command(hide = true)]
    ResourceWorker,
    /// Kiểm tra môi trường. Mã 0 khi không có FAIL
    Doctor {
        /// Không dùng mạng (mặc định)
        #[arg(long, conflicts_with = "live")]
        offline: bool,
        /// Thêm kiểm tra tunnel và lượt MCP của dự án này
        #[arg(long)]
        live: bool,
        /// Lượt MCP cần xem, khi dự án có nhiều lượt đang mở
        #[arg(long, value_name = "RUN", requires = "live")]
        run: Option<String>,
        /// Bạn xác nhận chính bạn thấy ChatGPT Free thực hiện lượt này. Dùng mã do ntl doctor --live in ra
        #[arg(long, value_name = "RUN.EVIDENCE", num_args = 0..=1, default_missing_value = "", requires = "live", conflicts_with = "run")]
        attest_free: Option<String>,
    },
    /// Thu hồi quyền chia sẻ dự án, hủy các lượt Web và giữ nguyên bản vá
    Revoke,
    /// Tin cậy dự án này và khai báo test được phép chạy
    Init {
        /// id=lệnh, không qua shell. Dùng mảng JSON nếu tham số có dấu cách. Lặp được
        #[arg(long = "test", value_name = "ID=ARGV")]
        tests: Vec<String>,
        /// Thư mục chỉ đọc thêm vào sandbox cho mọi test, ví dụ toolchain ngoài /usr
        #[arg(long = "ro-bind", value_name = "DIR")]
        ro_binds: Vec<PathBuf>,
        /// Thời hạn mỗi test, giây
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=3600))]
        timeout: Option<u64>,
        /// Tệp hoặc thư mục cấm sửa. Lặp được
        #[arg(long)]
        protect: Vec<String>,
        /// Bản vá qua MCP cần duyệt từng hash (ask) hay tự áp dụng trong worktree (auto)
        #[arg(long)]
        write: Option<WritePolicy>,
        /// Với --write auto, chỉ tự áp dụng khi bản vá nằm gọn trong tệp hoặc thư mục này. Lặp được
        #[arg(long = "auto-path", value_name = "PATH")]
        auto_paths: Vec<String>,
        /// Cho phép bản vá sửa cả tệp test
        #[arg(long)]
        allow_test_edits: bool,
    },
    /// Tạo task và gói văn bản để dán vào ChatGPT Web
    Pack {
        /// Yêu cầu. Bỏ trống để đọc từ stdin
        request: Vec<String>,
        /// Tệp, glob, hoặc tệp:đầu-cuối để chỉ gửi vài dòng. Lặp được. Bỏ trống để ntl tự chọn
        #[arg(long = "file")]
        files: Vec<String>,
        /// Chế độ bạn sẽ chọn trong ChatGPT Web. ntl không tự chọn được
        #[arg(long)]
        mode: Option<WebMode>,
        /// manual: dán tay. web-mcp: ChatGPT gọi tool qua tunnel
        #[arg(long, default_value = "manual")]
        channel: Channel,
        /// Đồng ý chia sẻ danh sách tệp đã hiển thị
        #[arg(long)]
        yes: bool,
        /// Chỉ xem tệp nào sẽ được gửi và vì sao, không tạo task
        #[arg(long)]
        dry_run: bool,
        /// Chép gói vào clipboard X11 bằng xclip
        #[arg(long)]
        copy: bool,
    },
    /// Gửi thêm tệp hoặc thêm dòng cho gói đang chờ, khi ChatGPT nói còn thiếu
    More {
        /// Tệp, hoặc tệp:đầu-cuối
        #[arg(required = true)]
        files: Vec<String>,
        #[arg(long)]
        task: Option<String>,
        /// Chép gói vào clipboard X11 bằng xclip
        #[arg(long)]
        copy: bool,
    },
    /// Hỏi hoặc yêu cầu tiếp trên task đã xong, kèm tóm tắt từ nhật ký của ntl
    Follow {
        /// Câu hỏi hoặc yêu cầu. Bỏ trống để đọc từ stdin
        request: Vec<String>,
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        mode: Option<WebMode>,
        /// Gửi lại đủ mọi tệp, dùng khi bạn mở đoạn chat mới
        #[arg(long)]
        full: bool,
        /// Chép gói vào clipboard X11 bằng xclip
        #[arg(long)]
        copy: bool,
    },
    /// Auto và Think: cái gì dùng được, vì sao không có trong /models
    Modes {
        /// Bạn thấy tài khoản có chế độ này trên chatgpt.com
        #[arg(long, value_name = "MODE")]
        available: Option<WebMode>,
        /// Bạn thấy tài khoản không có chế độ này. ntl sẽ từ chối nó trong 24 giờ, không tự đổi
        #[arg(long, value_name = "MODE")]
        unavailable: Option<WebMode>,
        /// Chế độ của lượt ntl open --web vừa chạy mà bạn đang xác nhận
        #[arg(long, value_name = "MODE", requires = "saw")]
        trial: Option<WebMode>,
        /// Chế độ bạn thật sự thấy ChatGPT dùng ở lượt đó
        #[arg(long, value_name = "MODE", requires = "trial")]
        saw: Option<WebMode>,
    },
    /// Kiểm tra phản hồi, vá worktree, chạy test, tạo gói tiếp theo nếu còn đỏ
    Apply {
        /// Tệp phản hồi, - để đọc stdin, bỏ trống để đọc clipboard X11
        response: Option<PathBuf>,
        /// Chỉ kiểm tra, không ghi
        #[arg(long)]
        dry_run: bool,
        /// Chế độ bạn nhìn thấy trong ChatGPT ở lượt này
        #[arg(long)]
        saw_mode: Option<WebMode>,
    },
    /// Duyệt một đề xuất từ MCP theo hash
    Approve { patch_sha256: String },
    /// Chạy test trong allowlist trên worktree của task
    Test {
        test_id: Option<String>,
        #[arg(long)]
        task: Option<String>,
    },
    /// Trạng thái task
    Status {
        #[arg(long)]
        task: Option<String>,
    },
    /// Mở lại task đã hủy, hết hạn hoặc bị ngắt giữa lúc ghi
    Resume {
        #[arg(long)]
        task: Option<String>,
        /// Trả các tệp ghi dở về bản cũ
        #[arg(long)]
        rollback: bool,
    },
    /// Hủy task, dừng test đang chạy và vô hiệu phản hồi đến muộn
    Cancel {
        #[arg(long)]
        task: Option<String>,
    },
    /// Đưa bản vá đã đạt test vào cây chính, sau khi bạn xem đúng diff đó. Không commit
    Take {
        #[arg(long)]
        task: Option<String>,
        /// diff_sha256 của diff bạn đã xem, do ntl report hoặc ntl take --dry-run in ra
        #[arg(long)]
        sha: Option<String>,
        /// Task khác cũng sửa tệp này và bạn chọn bản này
        #[arg(long)]
        prefer: bool,
        /// Đồng ý mà không hỏi lại
        #[arg(long)]
        yes: bool,
        /// Chỉ kiểm tra, không ghi
        #[arg(long)]
        dry_run: bool,
    },
    /// Báo cáo bằng chứng và xuất diff cuối
    Report {
        #[arg(long)]
        task: Option<String>,
    },
    /// Mở OpenCode trong profile riêng, không provider, không mạng ngoài. Không cách ly được thì không mở
    Open {
        /// Gửi yêu cầu vào đoạn chat ChatGPT Web của bạn qua thẻ NTL. OpenCode vẫn không có mạng ngoài
        #[arg(long, conflicts_with = "chatgpt")]
        web: bool,
        /// Với --web: thêm một chế độ chưa được chứng minh để thử
        #[arg(long, value_name = "MODE", requires = "web")]
        trial: Option<WebMode>,
        /// Với --web: đồng ý chia sẻ dự án này mà không hỏi
        #[arg(long, requires = "web")]
        yes: bool,
        /// Với --web: không mở cửa sổ trình duyệt
        #[arg(long, requires = "web")]
        no_browser: bool,
        /// Chỉ cho provider openai, có mạng, sau khi đã ntl auth login
        #[arg(long)]
        chatgpt: bool,
        /// Bạn đã tắt việc ứng dụng khác dùng credit trong ChatGPT, Settings, Usage. Bắt buộc với --chatgpt
        #[arg(long, requires = "chatgpt")]
        credits_off: bool,
        /// Tham số chuyển cho opencode, đặt sau --
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Tiếp tục phiên đã ghép với ChatGPT của repo này, gõ được ngay. Không ghi chế độ thì dùng lại chế độ lần trước
    Go {
        /// Cho lối mở XFCE: chỉ chọn từ các dự án đã cho phép chia sẻ
        #[arg(long)]
        desktop: bool,
        /// auto hoặc think. Đây là đoạn chat sẽ nhận yêu cầu, ntl không đổi được chế độ trên web
        mode: Option<WebMode>,
        /// Phiên sạch và đoạn chat mới, không nối gì với phiên cũ
        #[arg(long, conflicts_with_all = ["pick", "session", "save_chat"])]
        new: bool,
        /// Hiện danh sách phiên đã ghép để chọn lại
        #[arg(long, conflicts_with = "session")]
        pick: bool,
        /// Đúng phiên này của repo này
        #[arg(long, value_name = "ID")]
        session: Option<String>,
        /// Dùng khi lời xác nhận chế độ thiếu hoặc đã quá 7 ngày. Vẫn trong đoạn chat cũ
        #[arg(long)]
        trial: bool,
        /// Dán liên kết đoạn chat của phiên này một lần, để ntl tự mở lại khi thẻ vắng. Không mở OpenCode
        #[arg(long)]
        save_chat: bool,
        /// Không bao giờ tự mở cửa sổ hay thẻ trình duyệt
        #[arg(long)]
        no_browser: bool,
        /// Chỉ cho xem sẽ mở phiên nào, hoặc sẽ xin quyền gì ở repo mới. Không lưu, không mở
        #[arg(long)]
        dry_run: bool,
    },
    /// Đăng nhập nằm trong profile OpenCode riêng của ntl. Không đụng OpenCode thường
    Auth {
        #[command(subcommand)]
        command: AuthCmd,
    },
    /// Lần đầu: mở cửa sổ trình duyệt riêng để bạn tự đăng nhập ChatGPT Free. Chạy lại bất cứ lúc nào
    Setup {
        /// Trình duyệt họ Chromium cần dùng. Bỏ trống để ntl tự tìm
        #[arg(long, value_name = "FILE")]
        browser: Option<PathBuf>,
        /// Bạn thấy gì trong cửa sổ của ntl
        #[arg(long)]
        account: Option<browser::Account>,
        /// Bạn thấy gì ở chatgpt.com/plugins khi bấm dấu +
        #[arg(long)]
        custom_mcp: Option<browser::CustomMcp>,
    },
    /// Đường để ChatGPT gọi tới ntl trên máy này, cho ntl open --web
    Tunnel {
        #[command(subcommand)]
        command: TunnelCmd,
    },
    /// Cửa sổ trình duyệt riêng của ntl. ntl không đọc nội dung trang hay đăng nhập
    Browser {
        #[command(subcommand)]
        command: BrowserCmd,
    },
    /// Bằng chứng về chi phí của lần ntl open gần nhất
    Cost,
    /// Thử MCP từ chính ChatGPT trên repo mồi, không đụng dự án thật
    Probe {
        #[command(subcommand)]
        command: ProbeCmd,
    },
    /// Xóa worktree của các task đã kết thúc
    Clean,
    /// MCP server
    Mcp {
        #[command(subcommand)]
        command: McpCmd,
    },
    /// Hồ sơ tài khoản: mỗi hồ sơ có trình duyệt, tunnel, khóa, phiên và dự án riêng
    Profile {
        #[command(subcommand)]
        command: profile::Cmd,
    },
    /// Trang quản trị trên 127.0.0.1, chỉ chạy khi bạn mở
    Dashboard {
        #[command(subcommand)]
        command: dashboard::Cmd,
    },
    /// Hướng dẫn theo loại việc cho ChatGPT
    Skills {
        #[command(subcommand)]
        command: skills::Cmd,
    },
    /// Bản mới đặt cạnh bản đang dùng, kiểm chứng rồi mới đổi
    Update {
        #[command(subcommand)]
        command: update::Cmd,
    },
    /// Số đo cục bộ và tự đánh giá
    Improve {
        #[command(subcommand)]
        command: improve::Cmd,
    },
    /// Khay ảnh, PDF và tệp chữ bạn chủ động chọn để gửi ChatGPT, cho terminal không dán được
    Attach {
        #[arg(long, value_name = "ID")]
        session: String,
        #[command(subcommand)]
        command: attach::Cmd,
    },
    /// Xem hoặc đổi một lựa chọn: ntl settings parallel 3
    Settings {
        #[arg(requires = "value")]
        name: Option<String>,
        value: Option<String>,
    },
    /// Cài lối mở NTL và plugin lệnh OpenCode (không đăng ký provider)
    Install {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, hide = true)]
        managed: bool,
    },
    /// Gỡ các tệp ntl đã cài, giữ tệp bạn đã sửa
    Uninstall {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, hide = true)]
        managed: bool,
        /// Xóa cả trạng thái, cấu hình tin cậy và worktree
        #[arg(long)]
        purge: bool,
    },
    /// Một yêu cầu JSON từ plugin OpenCode qua stdin
    #[command(hide = true)]
    Rpc,
    /// Giải mã tệp đính kèm bên trong bubblewrap
    #[command(hide = true)]
    AttachWorker { kind: String },
    /// Cầu nối bên trong ntl open --web
    #[command(hide = true)]
    WebHost {
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
enum TunnelCmd {
    /// Lưu tunnel_id và hỏi runtime key trên terminal, không hiện ra. Không tạo gì trên Platform
    Setup {
        tunnel_id: String,
        /// tunnel-client cần dùng. Bỏ trống để tìm trong PATH
        #[arg(long, value_name = "FILE")]
        client: Option<PathBuf>,
        /// Nơi giữ khóa: file (mặc định) hoặc keyring. Bỏ trống khi cài lại thì giữ nơi đang dùng
        #[arg(long)]
        store: Option<tunnel::KeyStore>,
        #[arg(long, hide = true)]
        control_plane: Option<String>,
    },
    /// Chạy tunnel-client ở nền và chờ sẵn sàng
    Start {
        #[arg(long, hide = true)]
        mock: bool,
    },
    /// Ngắt ngay: ChatGPT không gọi được máy này nữa
    Stop,
    /// tunnel-client có chạy và sẵn sàng không
    Status,
    /// Ngắt và xóa khóa khỏi máy này
    Forget,
}

#[derive(Subcommand)]
enum BrowserCmd {
    /// Cửa sổ có đang mở không, và những gì bạn đã xác nhận
    Status,
    /// Mở cửa sổ với đăng nhập đã lưu
    Open {
        /// Mở trang Plugins thay cho trang chat
        #[arg(long)]
        plugins: bool,
    },
    /// Đóng cửa sổ của ntl, giữ đăng nhập. Không đụng trình duyệt khác
    Close,
    /// Xóa hẳn profile này, gồm cả đăng nhập
    Forget {
        /// Đồng ý xóa mà không hỏi lại
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum AuthCmd {
    /// Loại đăng nhập đang lưu, không in khóa hay email
    Status {
        #[arg(long, default_value = "chatgpt")]
        profile: Profile,
    },
    /// Đăng nhập bằng "Sign in with ChatGPT" chính thức. Chỉ đăng nhập, không mở phiên
    Login,
    /// Gỡ một đăng nhập. Dùng được cả khi ntl open từ chối profile
    Logout {
        #[arg(long)]
        profile: Profile,
        /// Mã do ntl auth status in ra, cần khi có nhiều đăng nhập
        #[arg(long, value_name = "ID")]
        credential: Option<String>,
        /// Chỉ cho xem sẽ gỡ gì
        #[arg(long)]
        dry_run: bool,
        /// Đồng ý gỡ mà không hỏi lại
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum ProbeCmd {
    /// Tạo repo mồi, giá trị ngẫu nhiên và prompt để dán vào ChatGPT
    Start,
    /// Xem lượt vừa rồi đã qua bước nào
    Check,
    /// Thu hồi lượt đang mở: bằng chứng và lời xác nhận của nó mất giá trị
    Revoke,
}

#[derive(Subcommand)]
enum McpCmd {
    /// Chạy trên stdio cho dự án ở --root
    Serve {
        /// Phục vụ mọi dự án đang dùng ntl open --web, và thêm thẻ NTL. Không cần --root
        #[arg(long)]
        web: bool,
        /// Client là bài thử: mọi bằng chứng ghi được mang nhãn mock
        #[arg(long)]
        mock: bool,
    },
}

const PROTOCOL: u32 = 1;
const MAX_MESSAGE: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rpc {
    protocol_version: u32,
    request_id: String,
    session_id: String,
    workspace_id: Option<String>,
    operation: String,
    payload: Payload,
    /// Unix seconds
    deadline: u64,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Payload {
    directory: PathBuf,
    text: String,
    files: Vec<String>,
    mode: Option<WebMode>,
    web_mcp: bool,
    yes: bool,
    copy: bool,
    flag: bool,
    full: bool,
}

fn read_limited(mut from: impl Read) -> Res<Vec<u8>> {
    let mut bytes = vec![];
    from.by_ref().take(MAX_MESSAGE + 1).read_to_end(&mut bytes).map_err(io("đọc đầu vào"))?;
    if bytes.len() as u64 > MAX_MESSAGE { err("LIMIT", "đầu vào lớn hơn 2 MiB") } else { Ok(bytes) }
}

/// Runs only when the user asks for it, right after they pressed Copy in ChatGPT.
fn from_clipboard() -> Res<Vec<u8>> {
    match std::process::Command::new("xclip").args(["-selection", "clipboard", "-o"]).stdin(std::process::Stdio::null()).output()
    {
        Ok(out) if out.status.success() && !out.stdout.is_empty() => read_limited(out.stdout.as_slice()),
        _ => err("SCHEMA", "clipboard trống hoặc không có xclip. Lưu phản hồi thành tệp rồi chạy: ntl apply <tệp>"),
    }
}

fn copy_to_clipboard(result: &mut Value) {
    let packet = result["packet"].as_str().or_else(|| result["next_packet"].as_str()).map(PathBuf::from);
    let copied = packet.and_then(|p| std::fs::File::open(p).ok()).is_some_and(|file| {
        std::process::Command::new("xclip")
            .args(["-selection", "clipboard"])
            .stdin(file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    });
    result["copied"] = json!(copied);
}

fn rpc(paths: &Paths) -> Value {
    let mut id = Value::Null;
    let result = (|| {
        let bytes = read_limited(std::io::stdin().lock())?;
        let raw: Value = serde_json::from_slice(&bytes).map_err(|e| NtlError { code: "SCHEMA", message: format!("RPC: {e}") })?;
        id = raw["request_id"].clone();
        if raw["protocol_version"] != PROTOCOL {
            return err(
                "SCHEMA",
                format!("plugin dùng giao thức {}, ntl dùng {PROTOCOL}. Chạy lại: ntl install", raw["protocol_version"]),
            );
        }
        let call: Rpc = serde_json::from_value(raw).map_err(|e| NtlError { code: "SCHEMA", message: format!("RPC: {e}") })?;
        if call.protocol_version != PROTOCOL || now() > call.deadline {
            return err("EXPIRED", "yêu cầu đã quá hạn");
        }
        let p = call.payload;
        // Empty on OpenCode's home screen, before any session exists.
        let session = Some(call.session_id.as_str()).filter(|s| !s.is_empty());
        let project = Project::find(paths, &p.directory);
        match call.operation.as_str() {
            "doctor" => return capability::doctor(paths, project, p.flag, None),
            "modes" => {
                if let Some(mode) = p.mode {
                    let Some(session) = session else {
                        return err("STATE", "chưa có phiên OpenCode. Mở một phiên rồi chọn lại, hoặc dùng /ntl --auto");
                    };
                    modes::select(paths, session, mode)?;
                }
                // The home screen has no session, so nothing there is "this session's".
                return Ok(modes::report(paths, Some(&call.session_id), project.as_ref().ok()));
            }
            _ => {}
        }
        let project = project?;
        if call.workspace_id.is_some_and(|w| w != project.workspace_id) {
            return err("UNAUTHORIZED", "workspace_id không khớp thư mục");
        }
        let mut store = Store { paths, project };
        // The work of the mode the user is looking at. Without any there, it is the task of the session's last request.
        let of_mode = || p.mode.and_then(|mode| store.of_mode(session, mode));
        let mut result = match call.operation.as_str() {
            "pack" => {
                let hash = sha256(format!("{:?}{:?}{:?}{}", p.text, p.files, p.mode, p.web_mcp).as_bytes());
                store.start(StartOptions {
                    request: p.text,
                    channel: if p.web_mcp { Channel::WebMcp } else { Channel::Manual },
                    mode: p.mode,
                    files: p.files,
                    confirmed: p.yes,
                    oc_session: session.map(str::to_string),
                    rpc_request: Some((call.request_id, hash)),
                })
            }
            "apply" if p.text.trim().is_empty() => store.apply(&from_clipboard()?, p.flag, session, p.mode),
            "apply" => store.apply(p.text.as_bytes(), p.flag, session, p.mode),
            "approve" => store.approve(p.text.trim(), session),
            "follow" => store.follow(&p.text, p.mode, p.full, None, session),
            "more" => store.more(&p.files, None, session),
            "status" => store.status(of_mode().as_deref(), session),
            "report" => report(&store, of_mode().as_deref(), session),
            "take" => {
                // Without a hash this only shows what would be written.
                let seen = Some(p.text.trim()).filter(|t| !t.is_empty());
                store.take(of_mode().as_deref(), session, seen, p.flag, seen.is_none())
            }
            "pair" => {
                let Some(session) = session else { return err("STATE", "chưa có phiên OpenCode") };
                relay::pair(paths, &store.project.workspace_id, session)
                    .map(|link| json!({"mode": link.mode, "next": "cửa sổ ghép mới đang mở, làm theo dòng trong phiên"}))
            }
            "chat" => {
                let Some(session) = session else { return err("STATE", "chưa có phiên OpenCode") };
                let given = p.text.trim().to_string();
                let url = if given.is_empty() { String::from_utf8_lossy(&from_clipboard()?).trim().to_string() } else { given };
                let link = relay::latest(paths, &store.project.workspace_id, session);
                let Some(link) = link else { return err("STATE", "phiên này chưa ghép với đoạn chat nào") };
                resume::keep_chat(paths, &link, &url).map(|()| json!({"mode": link.mode, "saved": true}))
            }
            "files" => {
                let Some(session) = session else {
                    return err("STATE", "chưa có phiên OpenCode. Gửi một câu trước, hoặc dán ảnh thẳng vào ô nhập");
                };
                let text = p.text.trim();
                let command = match text.split_once(char::is_whitespace).map_or((text, ""), |(a, b)| (a, b.trim())) {
                    ("", _) => attach::Cmd::List,
                    ("paste", "") => attach::Cmd::Paste,
                    ("add", file) if !file.is_empty() => {
                        attach::Cmd::Add { files: vec![PathBuf::from(file.trim_matches(['"', '\'']))] }
                    }
                    ("remove", id) if !id.is_empty() => attach::Cmd::Remove { id: id.into() },
                    ("use", "") => match p.mode {
                        Some(mode) => attach::Cmd::Use { mode },
                        None => return err("STATE", "chưa rõ model đang chọn. Chọn trong /models rồi gõ lại"),
                    },
                    _ => {
                        return err(
                            "SCHEMA",
                            "dùng: /ntl-files, /ntl-files add <tệp>, /ntl-files use, /ntl-files remove <id>, /ntl-files remove all",
                        );
                    }
                };
                attach::run(paths, &p.directory, session, command, p.mode)
            }
            "test" => store.test(None, None, session),
            "cancel" => store.cancel(None, session),
            "resume" => store.resume(None, p.flag, session),
            other => err("SCHEMA", format!("không có thao tác {other}")),
        }?;
        if p.copy && matches!(call.operation.as_str(), "pack" | "apply" | "resume" | "follow" | "more") {
            copy_to_clipboard(&mut result);
        }
        Ok(result)
    })();
    match result {
        Ok(result) => json!({"protocol_version": PROTOCOL, "request_id": id, "ok": true, "result": result}),
        Err(e) => {
            json!({"protocol_version": PROTOCOL, "request_id": id, "ok": false, "error": {"code": e.code, "message": policy::redact(&e.message)}})
        }
    }
}

fn init(paths: &Paths, dir: &std::path::Path, cmd: Cmd) -> Res<Value> {
    let Cmd::Init { tests, ro_binds, timeout, protect, write, auto_paths, allow_test_edits } = cmd else {
        unreachable!("caller matched Init")
    };
    let root = config::repo_root(dir)?;
    if paths.home.starts_with(&root) {
        return err("POLICY", "không tin cậy thư mục home hoặc thư mục cha của nó");
    }
    let mut project = Project::load_id(paths, &config::workspace_id(&root))
        .or_else(|e| if Project::file(paths, &config::workspace_id(&root)).exists() { Err(e) } else { Ok(Project::new(root)) })?;
    for spec in &tests {
        let spec = config::parse_test(spec)?;
        project.tests.retain(|t| t.id != spec.id);
        project.tests.push(spec);
    }
    for test in &mut project.tests {
        if let Some(t) = timeout {
            test.timeout_s = t;
        }
        for bind in &ro_binds {
            let bind = std::fs::canonicalize(bind).map_err(io(bind.display()))?;
            if !test.ro_binds.contains(&bind) {
                test.ro_binds.push(bind);
            }
        }
    }
    for path in protect {
        policy::check_path(&path)?;
        if !project.protected.contains(&path) {
            project.protected.push(path);
        }
    }
    for path in auto_paths {
        policy::check_path(&path)?;
        if !project.auto_paths.contains(&path) {
            project.auto_paths.push(path);
        }
    }
    project.write_policy = write.unwrap_or(project.write_policy);
    project.protect_tests &= !allow_test_edits;
    project.save(paths)?;
    let file = Project::file(paths, &project.workspace_id);
    Ok(json!({"config": file, "project": project}))
}

/// What ntl saw itself, and beside it what became of the request and ChatGPT's words.
fn report(store: &Store, task_id: Option<&str>, session: Option<&str>) -> Res<Value> {
    let mut report = store.report(task_id, session)?;
    report["turn"] = relay::told(store.paths, report["task_id"].as_str().unwrap_or(""));
    Ok(report)
}

fn agreed(question: &str) -> Res<bool> {
    eprint!("{question} [y/N] ");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(io("stdin"))?;
    Ok(answer.trim().eq_ignore_ascii_case("y"))
}

fn request_text(words: Vec<String>) -> Res<String> {
    if !words.is_empty() {
        return Ok(words.join(" "));
    }
    Ok(String::from_utf8_lossy(&read_limited(std::io::stdin().lock())?).into_owned())
}

fn run(paths: &Paths, cli: Cli) -> Res<Value> {
    let dir = match cli.root {
        Some(d) => std::fs::canonicalize(&d).map_err(io(d.display()))?,
        None => std::env::current_dir().map_err(io("cwd"))?,
    };
    let store = || Ok(Store { paths, project: Project::find(paths, &dir)? });
    match cli.command {
        Cmd::OpencodeCheck => guard::opencode_check(paths),
        Cmd::OpencodeStatus => Ok(guard::opencode_status(paths)),
        Cmd::OpencodeCompatChild { binary } => guard::opencode_compat_child(&binary),
        Cmd::ResourceWorker => browser::resource_worker(paths),
        Cmd::Doctor { live, run, attest_free, .. } => {
            let project = Project::find(paths, &dir);
            let run = match (attest_free, &project) {
                (None, _) => run,
                (Some(proof), Ok(p)) => Some(evidence::attest(paths, &p.workspace_id, &proof)?),
                (Some(_), Err(e)) => return Err(e.clone()),
            };
            let mut report = capability::doctor(paths, project, live, run.as_deref())?;
            report["opencode"] = guard::opencode_status(paths);
            report["update"] = update::status(paths).unwrap_or_else(|e| json!({"error":e.code}));
            Ok(report)
        }
        cmd @ Cmd::Init { .. } => init(paths, &dir, cmd),
        Cmd::Revoke => Project::find(paths, &dir)?.revoke(paths),
        Cmd::Pack { request, files, mode, channel, yes, dry_run, copy } => {
            let request = request_text(request)?;
            if dry_run {
                return store()?.preview(&request, &files);
            }
            let start = |confirmed| StartOptions {
                request: request.clone(),
                channel,
                mode,
                files: files.clone(),
                confirmed,
                oc_session: None,
                rpc_request: None,
            };
            let mut store = store()?;
            let mut result = store.start(start(yes));
            if let Err(e) = &result
                && e.code == "NEEDS_CONFIRM"
                && e.message.contains("--yes")
                && std::io::stdin().is_terminal()
                && !cli.json
                && agreed(&format!("{}\nĐồng ý chia sẻ?", e.message))?
            {
                result = store.start(start(true));
            }
            let mut result = result?;
            if copy {
                copy_to_clipboard(&mut result);
            }
            Ok(result)
        }
        Cmd::More { files, task, copy } => {
            let mut result = store()?.more(&files, task.as_deref(), None)?;
            if copy {
                copy_to_clipboard(&mut result);
            }
            Ok(result)
        }
        Cmd::Follow { request, task, mode, full, copy } => {
            let mut result = store()?.follow(&request_text(request)?, mode, full, task.as_deref(), None)?;
            if copy {
                copy_to_clipboard(&mut result);
            }
            Ok(result)
        }
        Cmd::Modes { available, unavailable, trial, saw } => {
            if let (Some(asked), Some(saw)) = (trial, saw) {
                relay::attest(paths, asked, saw)?;
            }
            for (mode, seen) in [(available, true), (unavailable, false)] {
                if let Some(mode) = mode {
                    modes::observe(paths, mode, seen)?;
                }
            }
            Ok(modes::report(paths, None, Project::find(paths, &dir).ok().as_ref()))
        }
        Cmd::Apply { response, dry_run, saw_mode } => {
            let bytes = match response {
                None => from_clipboard()?,
                Some(p) if p.as_os_str() == "-" => read_limited(std::io::stdin().lock())?,
                Some(p) => read_limited(std::fs::File::open(&p).map_err(io(p.display()))?)?,
            };
            store()?.apply(&bytes, dry_run, None, saw_mode)
        }
        Cmd::Approve { patch_sha256 } => store()?.approve(&patch_sha256, None),
        Cmd::Test { test_id, task } => store()?.test(task.as_deref(), test_id.as_deref(), None),
        Cmd::Status { task } => store()?.status(task.as_deref(), None),
        Cmd::Resume { task, rollback } => store()?.resume(task.as_deref(), rollback, None),
        Cmd::Cancel { task } => store()?.cancel(task.as_deref(), None),
        Cmd::Take { task, sha, prefer, yes, dry_run } => {
            let store = store()?;
            let plan = match store.take(task.as_deref(), None, None, prefer, true) {
                Err(e) if !dry_run && e.code == "RECOVERY" => return store.take(task.as_deref(), None, None, prefer, false),
                result => result?,
            };
            if dry_run || plan["taken"] == true {
                return Ok(plan);
            }
            let ask = !yes && std::io::stdin().is_terminal() && !cli.json;
            let question = || format!("{}\nGhi các tệp này vào cây chính?", plan["diff"].as_str().unwrap_or(""));
            if !(yes || ask && agreed(&question())?) {
                return err("NEEDS_CONFIRM", "chưa ghi gì. Xem diff bằng ntl take --dry-run, rồi thêm --yes");
            }
            let seen = sha.as_deref().or(plan["diff_sha256"].as_str());
            store.take(plan["task_id"].as_str(), None, seen, prefer, false)
        }
        Cmd::Report { task } => report(&store()?, task.as_deref(), None),
        // OpenCode owned the terminal; its exit code is the whole answer.
        Cmd::Open { web, trial, yes, no_browser, chatgpt, credits_off, args } => {
            update::trigger_on_launch(paths);
            let _lease = update::session_lease(paths)?;
            let access = match (web, chatgpt) {
                (true, _) => Access::Web { trial, browser: !no_browser, go: None },
                (_, true) => Access::Plan { credits_off },
                _ => Access::Strict,
            };
            let agree = |what: &str| Ok(yes || (std::io::stdin().is_terminal() && !cli.json && agreed(&format!("{what}?"))?));
            std::process::exit(guard::open(paths, &dir, access, &args, agree)?.into())
        }
        Cmd::Go { mode, desktop, new, pick, session, trial, save_chat, no_browser, dry_run } => {
            let dir = if desktop { resume::desktop_project(paths)? } else { dir };
            let _lease = if dry_run || save_chat {
                None
            } else {
                update::trigger_on_launch(paths);
                Some(update::session_lease(paths)?)
            };
            let agree = |what: &str| Ok(std::io::stdin().is_terminal() && !cli.json && agreed(&format!("{what}?"))?);
            let options = resume::Options { mode, new, pick, session, trial, save_chat, browser: !no_browser, dry_run };
            std::process::exit(resume::go(paths, &dir, &options, cli.json, agree)?.into())
        }
        Cmd::Auth { command: AuthCmd::Status { profile } } => guard::auth_status(paths, profile),
        Cmd::Auth { command: AuthCmd::Login } => guard::auth_login(paths),
        Cmd::Auth { command: AuthCmd::Logout { profile, credential, dry_run, yes } } => {
            guard::auth_logout(paths, profile, credential.as_deref(), dry_run, |what| {
                Ok(yes || (std::io::stdin().is_terminal() && !cli.json && agreed(&format!("{what}?"))?))
            })
        }
        Cmd::Setup { browser, account, custom_mcp } => browser::setup(paths, browser.as_deref(), account, custom_mcp),
        Cmd::Tunnel { command: TunnelCmd::Setup { tunnel_id, client, store, control_plane } } => {
            tunnel::setup(paths, &tunnel_id, client.as_deref(), control_plane, store)
        }
        Cmd::Tunnel { command: TunnelCmd::Start { mock } } => tunnel::start(paths, mock),
        Cmd::Tunnel { command: TunnelCmd::Stop } => tunnel::stop(paths),
        Cmd::Tunnel { command: TunnelCmd::Status } => Ok(tunnel::status(paths)),
        Cmd::Tunnel { command: TunnelCmd::Forget } => tunnel::forget(paths),
        Cmd::Browser { command: BrowserCmd::Status } => Ok(browser::status(paths)),
        Cmd::Browser { command: BrowserCmd::Open { plugins } } => browser::open(paths, plugins),
        Cmd::Browser { command: BrowserCmd::Close } => browser::close(paths),
        Cmd::Browser { command: BrowserCmd::Forget { yes } } => {
            browser::forget(
                paths,
                |what| Ok(yes || (std::io::stdin().is_terminal() && !cli.json && agreed(&format!("{what}?"))?)),
            )
        }
        Cmd::Profile { command } => profile::run(paths, Project::find(paths, &dir), command),
        Cmd::Dashboard { command } => dashboard::run(paths, Project::find(paths, &dir), command),
        Cmd::Skills { command } => skills::run(paths, Project::find(paths, &dir), command),
        Cmd::Update { command } => update::run(paths, command),
        Cmd::Improve { command } => improve::run(paths, Project::find(paths, &dir), command),
        Cmd::Settings { name, value } => settings::run(paths, name.as_deref().zip(value.as_deref())),
        Cmd::Attach { session, command } => attach::run(paths, &dir, &session, command, None),
        Cmd::Cost => Ok(guard::last_report(paths)),
        Cmd::Probe { command: ProbeCmd::Start } => probe::start(paths),
        Cmd::Probe { command: ProbeCmd::Check } => probe::check(paths),
        Cmd::Probe { command: ProbeCmd::Revoke } => probe::revoke(paths),
        Cmd::Clean => store()?.clean(),
        Cmd::Install { dry_run, managed } => install::install(paths, dry_run, managed),
        Cmd::Uninstall { dry_run, purge, managed: _ } => install::uninstall(paths, dry_run, purge),
        Cmd::Mcp { .. } | Cmd::Rpc | Cmd::WebHost { .. } | Cmd::AttachWorker { .. } => unreachable!("handled in main"),
    }
}

/// `key: value` lines; multi-line strings such as diffs go last, verbatim.
fn human(value: &Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    match value {
        Value::Object(map) => {
            let (long, short): (Vec<_>, Vec<_>) = map.iter().partition(|(_, v)| v.as_str().is_some_and(|s| s.contains('\n')));
            for (key, v) in short.into_iter().filter(|(_, v)| !v.is_null()) {
                match v {
                    Value::Object(m) if !m.is_empty() => {
                        out.push_str(&format!("{pad}{key}:\n"));
                        human(v, indent + 2, out);
                    }
                    Value::Array(items) if !items.is_empty() => {
                        out.push_str(&format!("{pad}{key}:\n"));
                        for item in items {
                            human(item, indent + 2, out);
                        }
                    }
                    v => out.push_str(&format!("{pad}{key}: {}\n", v.as_str().map_or_else(|| v.to_string(), str::to_string))),
                }
            }
            for (key, v) in long {
                out.push_str(&format!("{pad}{key}:\n{}\n", v.as_str().unwrap_or("").trim_end()));
            }
        }
        v => out.push_str(&format!("{pad}{}\n", v.as_str().map_or_else(|| v.to_string(), str::to_string))),
    }
}

fn render(command: &str, value: &Value) -> String {
    let mut out = String::new();
    if command == "doctor" {
        for c in value["checks"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "{:<8} {:<22} {}\n",
                c["result"].as_str().unwrap_or(""),
                c["id"].as_str().unwrap_or(""),
                c["detail"].as_str().unwrap_or("")
            ));
        }
        out.push_str(&format!("Chế độ cao nhất hiện có: {}\n", value["highest_mode"].as_str().unwrap_or("")));
        out.push_str("NATIVE_UNPROTECTED: dùng ntl go để cách ly mạng. Think cần xác minh riêng từng tin.\n");
        human(&value["opencode"], 0, &mut out);
        human(&value["update"], 0, &mut out);
        return out;
    }
    for t in ["before", "after", "baseline", "tests"]
        .iter()
        .flat_map(|k| value[*k].as_array().into_iter().flatten().map(move |t| (*k, t)))
    {
        if let (k, Some(id)) = (t.0, t.1["id"].as_str()) {
            out.push_str(&format!("{k:<8} test {id}: {} ({} ms)\n", t.1["outcome"].as_str().unwrap_or("?"), t.1["ms"]));
        }
    }
    let mut rest = value.clone();
    if let Some(map) = rest.as_object_mut() {
        if command != "test" {
            for k in ["before", "after", "baseline", "tests"] {
                map.remove(k);
            }
        }
        if map.get("packet").is_some_and(|p| p.is_string()) && matches!(command, "pack" | "follow" | "more") {
            map.insert("next".into(), json!("dán nội dung packet vào ChatGPT Web, bấm Copy ở khối JSON trả lời, rồi: ntl apply"));
        }
    }
    human(&rest, 0, &mut out);
    out
}

/// A finished command whose tests are red still has to fail in scripts.
fn verdict(command: &str, value: &Value) -> u8 {
    let has = |list: &Value, key: &str, bad: &[&str]| {
        list.as_array().into_iter().flatten().any(|i| bad.contains(&i[key].as_str().unwrap_or("")))
    };
    match command {
        "doctor" if has(&value["checks"], "result", &["FAIL"]) => 1,
        "test" | "apply" if has(&value["tests"], "outcome", &["failed", "timeout", "cancelled"]) => 5,
        _ => 0,
    }
}

fn main() -> ExitCode {
    let matches = Cli::command().get_matches();
    let name = matches.subcommand_name().unwrap_or_default().to_string();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let as_json = cli.json;
    // The sandbox has no home to load paths from, and the worker needs none.
    if let Cmd::AttachWorker { kind } = &cli.command {
        return attach::worker(kind);
    }
    let result = Paths::load().and_then(|paths| {
        if matches!(
            cli.command,
            Cmd::Go { .. }
                | Cmd::Open { .. }
                | Cmd::WebHost { .. }
                | Cmd::Rpc
                | Cmd::Mcp { .. }
                | Cmd::Pack { .. }
                | Cmd::Tunnel { command: TunnelCmd::Start { .. } }
                | Cmd::Browser { command: BrowserCmd::Open { .. } }
        ) {
            profile::require_enabled(&paths)?;
        }
        if !matches!(
            cli.command,
            Cmd::Install { .. }
                | Cmd::Uninstall { .. }
                | Cmd::OpencodeStatus
                | Cmd::Cost
                | Cmd::Modes { available: None, unavailable: None, trial: None, saw: None }
                | Cmd::Tunnel { command: TunnelCmd::Status }
                | Cmd::Browser { command: BrowserCmd::Status }
        ) {
            paths.ensure()?;
        }
        match &cli.command {
            Cmd::Mcp { command: McpCmd::Serve { web, mock } } => {
                let _lease = update::session_lease(&paths)?;
                let dir = cli.root.clone().map_or_else(std::env::current_dir, Ok).map_err(io("cwd"))?;
                let project = if *web { None } else { Some(Project::find(&paths, &dir)?) };
                mcp::serve(paths, project, *mock).map(|()| None)
            }
            Cmd::WebHost { command } => {
                let _lease = update::session_lease(&paths)?;
                let dir = cli.root.clone().map_or_else(std::env::current_dir, Ok).map_err(io("cwd"))?;
                std::process::exit(web_host::run(paths, &dir, command)?.into())
            }
            Cmd::Rpc => Ok(Some(rpc(&paths))),
            _ => run(&paths, cli).map(Some),
        }
    });
    let (text, code) = match result {
        Ok(None) => return ExitCode::SUCCESS,
        Ok(Some(v)) if as_json || name == "rpc" => (format!("{v}\n"), verdict(&name, &v)),
        Ok(Some(v)) => (render(&name, &v), verdict(&name, &v)),
        Err(e) if as_json => (format!("{}\n", json!({"error": e.code, "message": policy::redact(&e.message)})), e.exit_code()),
        Err(e) => {
            eprintln!("Lỗi [{}]: {}", e.code, policy::redact(&e.message));
            return ExitCode::from(e.exit_code());
        }
    };
    let _ = std::io::stdout().write_all(text.as_bytes());
    ExitCode::from(code)
}
