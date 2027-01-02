//! Runs beside OpenCode inside the network namespace of `ntl open --web` and is the only thing OpenCode can reach.
//!
//! It speaks just enough of the OpenAI chat format for OpenCode's own provider package, and calls no model: a request
//! becomes a turn in `relay`, and the answer is what ChatGPT handed back through MCP. Requests OpenCode makes on its own
//! (titles, summaries, subagents) never become turns.
//!
//! OpenCode repeats a request after an error inside a stream. So failures are reported before the stream starts, as a
//! status it does not repeat, or as plain text once it has started; and a repeated request joins the turn it already has.
use crate::attach;
use crate::browser;
use crate::config::{Paths, Project, WebMode};
use crate::context;
use crate::policy;
use crate::relay::{self, Link, Turn, TurnState};
use crate::resume;
use crate::runner::Outcome;
use crate::session::{Channel, StartOptions, Status, Store, Task};
use crate::tunnel;
use crate::util::{NtlError, Res, broken, err, fault, io, now, random_hex, sha256};
use base64::prelude::{BASE64_STANDARD as STANDARD, Engine};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PROVIDER: &str = "ntl-web";
/// Set when the `ntl` outside the namespace may open chat windows, so OpenCode can say that one is coming.
pub const WINDOWS: &str = "NTL_WINDOWS";
/// For the plugin: `<session>:<mode>` that `ntl go` was asked for. OpenCode itself opens a session in its last mode.
pub const BEGIN: &str = "NTL_BEGIN";
const MAX_HEAD: usize = 32 * 1024;
/// OpenCode sends every image of the session again with each request, in base64.
const MAX_BODY: usize = 64 * 1024 * 1024;
const TICK: Duration = Duration::from_millis(200);
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// The request before this one may still be putting its last words on the wire.
const HOLD_WAIT: Duration = Duration::from_secs(2);
/// A different mode in this session can be frozen mid-commit during a suspend.
const ADMISSION_WAIT: Duration = Duration::from_secs(30);
/// How long a paired chat may stay silent before OpenCode offers a new code. Until then the old one can still come back.
const REPAIR_S: u64 = 120;
/// How long a chat that was lost may take to come back before the request goes to a new one, when that can be done.
const CARRY_AFTER_S: u64 = 60;
/// How long the browser and its cards get to come back for a session that has no chat of its own. Measured: 17 seconds.
const REOPEN_S: u64 = 45;
/// ChatGPT sometimes writes its answer in the chat and never hands it in. Its tools have long been quiet by then.
const UNSENT_S: u64 = 90;

struct Host {
    paths: Paths,
    root: PathBuf,
    token: String,
    port: u16,
    modes: Vec<WebMode>,
    /// `opencode run` prints nothing before the end, so the user could not see how to open the card.
    batch: bool,
    /// Turns someone here waits for. They end with OpenCode.
    waiting: Mutex<Vec<(Link, Turn, Project)>>,
}

/// The provider entry for OpenCode's configuration. `address` is filled in by `run`.
pub fn provider(modes: &[(WebMode, bool)]) -> Value {
    let models: serde_json::Map<String, Value> = modes
        .iter()
        .map(|(mode, _)| {
            let name = match mode {
                WebMode::Auto => "GPT Web Free Auto [AUTO_DEFAULT_REQUESTED]",
                WebMode::Think => "GPT Web Free Think [WAITING_FOR_THINK]",
            };
            // Only the newest message is sent; ChatGPT keeps the chat. A large limit stops OpenCode from compacting.
            // Without `variants` OpenCode offers low, medium and high, which would look like a switch for Think.
            (mode.name().into(), json!({"name": name, "variants": [], "capabilities": {"tools": true, "input": ["text", "image", "pdf"], "output": ["text"]}, "limit": {"context": 1_000_000, "output": 64_000}}))
        })
        .collect();
    json!({PROVIDER: {"name": "ChatGPT Web qua ntl", "package": "@opencode/ai/providers/openai-compatible",
        "settings": {"baseURL": "http://127.0.0.1:9/v1", "apiKey": "unset", "chunkTimeout": false}, "models": models}})
}

/// `command` is OpenCode and its arguments. Returns its exit code.
pub fn run(paths: Paths, root: &Path, command: &[String]) -> Res<u8> {
    let devices = std::fs::read_to_string("/proc/net/dev").map_err(io("/proc/net/dev"))?;
    if devices.matches(':').count() != 1 {
        return err("POLICY", "lệnh này chỉ chạy bên trong ntl open --web");
    }
    let mut config: Value = std::env::var("OPENCODE_CONFIG_CONTENT")
        .ok()
        .and_then(|c| serde_json::from_str(&c).ok())
        .map_or_else(|| err("CONFIG", "thiếu cấu hình của ntl open --web"), Ok)?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(io("127.0.0.1"))?;
    let port = listener.local_addr().map_err(io("127.0.0.1"))?.port();
    let token = random_hex(24)?;
    let provider = &mut config["providers"][PROVIDER];
    let modes = provider["models"].as_object().into_iter().flatten().filter_map(|(id, _)| WebMode::parse(id)).collect();
    provider["settings"]["baseURL"] = json!(format!("http://127.0.0.1:{port}/v1"));
    provider["settings"]["apiKey"] = json!(token);
    let Some((program, args)) = command.split_first() else { return err("CONFIG", "thiếu lệnh opencode") };
    let batch = args.first().is_some_and(|a| a == "run");
    let host = Arc::new(Host { paths, root: root.to_path_buf(), token, port, modes, batch, waiting: Mutex::default() });
    // A killed OpenCode leaves its turn open. With no card to ask about it, nobody else would end it.
    for (link, turn) in relay::orphans(&host.paths) {
        if let Ok(project) = Project::load_id(&host.paths, &link.workspace_id) {
            leave_turn(&host.paths, &link, &turn, project);
        }
    }
    let shared = host.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let host = shared.clone();
            std::thread::spawn(move || host.serve(stream));
        }
    });
    let status =
        Command::new(program).args(args).env("OPENCODE_CONFIG_CONTENT", config.to_string()).status().map_err(io("opencode"))?;
    // Leaving OpenCode in the middle of a turn ends its work like Esc does. Words that come later are kept.
    let left = std::mem::take(&mut *host.waiting.lock().expect("no panic while held"));
    for (link, turn, project) in left {
        leave_turn(&host.paths, &link, &turn, project);
    }
    use std::os::unix::process::ExitStatusExt;
    Ok(status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(1) as u8)
}

/// Cancels a request under way as Esc in OpenCode does: the card and ChatGPT lose the turn, then its task ends.
pub fn stop_turn(paths: &Paths, link: &Link, turn: &Turn, project: Option<Project>) {
    if relay::cancel(paths, &link.link_id, &turn.id).unwrap_or(true)
        && let Some(project) = project
    {
        let _ = Store { paths, project }.cancel(Some(&turn.task_id), Some(&link.session));
    }
}

/// The same for a turn whose OpenCode is gone.
fn leave_turn(paths: &Paths, link: &Link, turn: &Turn, project: Project) {
    if relay::leave(paths, &link.link_id, &turn.id).unwrap_or(true) {
        let _ = Store { paths, project }.cancel(Some(&turn.task_id), Some(&link.session));
    }
}

struct Request {
    session: String,
    model: String,
    /// The same for every try OpenCode makes at one request, and another one when the user sends again.
    trace: String,
    message_id: Option<String>,
    body: Value,
}

struct RequestKey {
    id: String,
    payload: String,
    legacy: String,
}

impl Request {
    fn key(&self, messages: &[Value]) -> RequestKey {
        // Include only user input, not partial/generated assistant replies that may differ after a reconnect.
        let said: Vec<&Value> = messages.iter().filter(|m| m["role"] == "user").collect();
        let payload = sha256(serde_json::to_vec(&said).expect("serializable").as_slice());
        let identity = if let Some(id) = &self.message_id {
            ("message", id.as_str())
        } else if !self.trace.is_empty() {
            ("trace", self.trace.as_str())
        } else {
            // Compatibility fallback when the client doesn't expose a message ID or a request trace.
            ("history", payload.as_str())
        };
        let id = sha256(serde_json::to_vec(&identity).expect("serializable").as_slice());
        let legacy = sha256(json!([self.model, self.trace, said]).to_string().as_bytes());
        RequestKey { id, payload, legacy }
    }
}

struct Refusal {
    status: &'static str,
    code: &'static str,
    message: String,
}

impl From<NtlError> for Refusal {
    // 400 is a status OpenCode shows and does not repeat.
    fn from(e: NtlError) -> Self {
        Self { status: "400 Bad Request", code: e.code, message: e.message }
    }
}

fn refuse(status: &'static str, message: &str) -> Refusal {
    Refusal { status, code: "REQUEST", message: message.into() }
}

/// The words of a message, and the files that came inside it. Something ntl does not know is refused, never dropped:
/// ChatGPT would answer as if it had seen it.
fn parts_of(content: &Value) -> Res<(String, Vec<attach::Input>)> {
    if let Some(text) = content.as_str() {
        return Ok((text.into(), vec![]));
    }
    let (mut out, mut files) = (vec![], vec![]);
    for part in content.as_array().into_iter().flatten() {
        if let Some(text) = part["text"].as_str() {
            out.push(text);
            continue;
        }
        let (data, name) = match part["type"].as_str() {
            Some("image_url") => {
                (part["image_url"]["url"].as_str().or(part["image_url"].as_str()), format!("anh-{}", files.len() + 1))
            }
            Some("file") => {
                let name = part["file"]["filename"].as_str().map_or_else(|| format!("tep-{}", files.len() + 1), str::to_string);
                (part["file"]["file_data"].as_str(), name)
            }
            _ => (None, String::new()),
        };
        // Only bytes that are here already. An address would make ntl fetch something.
        let bytes = data
            .and_then(|d| d.strip_prefix("data:"))
            .and_then(|d| d.split_once(";base64,"))
            .and_then(|(_, b)| STANDARD.decode(b).ok());
        match bytes {
            Some(bytes) => files.push(attach::Input { name, bytes }),
            None => return err("SCHEMA", "ntl không đọc được tệp đính kèm này. Dùng PNG, JPEG, WebP, PDF hoặc tệp chữ"),
        }
    }
    // OpenCode names each attached file by its place on this machine, which is nobody else's business.
    let shorten = |line: &str| match line.strip_prefix("Attached file: ").and_then(|p| p.rsplit_once('/')) {
        Some((_, name)) => format!("Attached file: {name}"),
        None => line.to_string(),
    };
    Ok((out.join("\n").lines().map(shorten).collect::<Vec<_>>().join("\n"), files))
}

/// OpenCode puts attached files into the message itself. Those obey the same rule as files ChatGPT asks for.
fn check_attachments(text: &str) -> Res<()> {
    for rest in text.split("<file name=\"").skip(1) {
        let name = rest.split('"').next().unwrap_or("");
        if policy::is_sensitive(name.trim_start_matches('/')) {
            return err("SECRET", format!("{name}: tệp nhạy cảm, không gửi lên ChatGPT"));
        }
    }
    Ok(())
}

impl Host {
    fn read(&self, stream: &mut TcpStream) -> Result<Request, Refusal> {
        let broken = |_| refuse("400 Bad Request", "yêu cầu bị ngắt");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let (mut bytes, mut chunk) = (vec![], [0u8; 16 * 1024]);
        let head_end = loop {
            if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                break at;
            }
            if bytes.len() > MAX_HEAD {
                return Err(refuse("431 Request Header Fields Too Large", "header quá lớn"));
            }
            match stream.read(&mut chunk).map_err(broken)? {
                0 => return Err(refuse("400 Bad Request", "yêu cầu bị ngắt")),
                n => bytes.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or("");
        let headers: Vec<(String, &str)> =
            lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim())).collect();
        let header = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| *v);
        // A web page could reach a loopback port through a renamed host, but not with these three.
        if header("host") != Some(&format!("127.0.0.1:{}", self.port)) || header("origin").is_some() {
            return Err(refuse("403 Forbidden", "nguồn gọi không hợp lệ"));
        }
        let given = header("authorization").and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
        if sha256(given.as_bytes()) != sha256(self.token.as_bytes()) {
            return Err(refuse("401 Unauthorized", "sai mã của phiên"));
        }
        if first != "POST /v1/chat/completions HTTP/1.1" {
            return Err(refuse("404 Not Found", "không có đường này"));
        }
        let Some(length) = header("content-length").and_then(|v| v.parse::<usize>().ok()) else {
            return Err(refuse("411 Length Required", "thiếu content-length"));
        };
        if length > MAX_BODY {
            return Err(refuse(
                "413 Content Too Large",
                "yêu cầu lớn hơn 64 MiB. Mở phiên mới bằng ntl go --new nếu phiên này có nhiều ảnh",
            ));
        }
        let mut body = bytes.split_off(head_end + 4);
        while body.len() < length {
            match stream.read(&mut chunk).map_err(broken)? {
                0 => return Err(refuse("400 Bad Request", "yêu cầu bị ngắt")),
                n => body.extend_from_slice(&chunk[..n]),
            }
        }
        body.truncate(length);
        let body: Value = serde_json::from_slice(&body).map_err(|_| refuse("400 Bad Request", "thân không phải JSON"))?;
        if header("x-opencode-parent-session-id").is_some() {
            return Err(refuse(
                "400 Bad Request",
                "ntl không chạy subagent của OpenCode: mỗi lượt con sẽ tốn thêm một lượt ChatGPT",
            ));
        }
        let session = header("x-opencode-session").unwrap_or("").to_string();
        let trace = header("traceparent").and_then(|t| t.split('-').nth(1)).unwrap_or("").to_string();
        let message_id = if let Some(id) = header("x-ntl-client-message-id") {
            if id.len() > 96
                || !id
                    .strip_prefix("msg_")
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
            {
                return Err(refuse("400 Bad Request", "ID tin nhắn của OpenCode không hợp lệ"));
            }
            Some(id.to_string())
        } else {
            None
        };
        Ok(Request { session, model: body["model"].as_str().unwrap_or("").into(), trace, message_id, body })
    }

    fn serve(&self, mut stream: TcpStream) {
        let outcome = self.read(&mut stream).and_then(|request| {
            if request.body["tools"].as_array().is_none_or(Vec::is_empty) {
                let mut reply = Reply::start(&mut stream, &request.model);
                reply.text(&housekeeping(&request.body));
                reply.finish();
                return Ok(());
            }
            self.turn(&mut stream, &request)
        });
        if let Err(r) = outcome {
            let body = json!({"error": {"message": format!("[{}] {}", r.code, policy::redact(&r.message)), "type": "ntl", "code": r.code}})
                .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                r.status,
                body.len()
            );
        }
    }

    fn turn(&self, stream: &mut TcpStream, request: &Request) -> Result<(), Refusal> {
        let Some(mode) = WebMode::parse(&request.model).filter(|m| self.modes.contains(m)) else {
            return Err(refuse("400 Bad Request", "model này không được bật"));
        };
        if request.session.is_empty() {
            return Err(refuse("400 Bad Request", "OpenCode không cho biết phiên nào gửi yêu cầu"));
        }
        let messages = request.body["messages"].as_array().map_or(&[][..], Vec::as_slice);
        let Some(last) = messages.last().filter(|m| m["role"] == "user") else {
            return Err(refuse("400 Bad Request", "không có yêu cầu mới của người dùng"));
        };
        if crate::settings::load(&self.paths).think_only {
            if mode != WebMode::Think {
                return err("POLICY", "Hồ sơ chỉ dùng Think. Chưa gửi.").map_err(Refusal::from);
            }
            return err(
                "WAITING_FOR_THINK",
                "ChatGPT chưa xác nhận được Think cho từng tin. Chưa gửi yêu cầu hoặc tệp. Không tự đổi chế độ.",
            )
            .map_err(Refusal::from);
        }
        let project = Project::find(&self.paths, &self.root)?;
        if !project.share_acknowledged {
            return err("NOT_TRUSTED", "dự án chưa được phép chia sẻ").map_err(Refusal::from);
        }
        // A production card cannot attest a composer selection for this exact message.
        // Reject before claiming a link, consuming the tray or waking a browser. OpenCode
        // retains the input in this session; this response must never create a relay task.
        if mode == WebMode::Think && !cfg!(debug_assertions) {
            crate::modes::check(&self.paths, mode)?;
            if std::env::var("NTL_CONFIRMED").is_ok_and(|list| list.split(',').any(|m| m == mode.name()))
                && let Some(reason) = relay::missing(&self.paths, mode)
            {
                return err("MODE_UNVERIFIED", reason).map_err(Refusal::from);
            }
            return err(
                "WAITING_FOR_THINK",
                "Host chưa xác minh được Think cho tin này. Chưa gửi, khay còn nguyên. \
                 Nếu muốn dùng mặc định Web, chọn Auto trong /models, kiểm tra tệp rồi tự gửi.",
            )
            .map_err(Refusal::from);
        }
        let key = request.key(messages);
        let mut link = relay::link(&self.paths, &project.workspace_id, &request.session, mode)?;
        let end = Instant::now() + ADMISSION_WAIT;
        let mut waited = false;
        let session_lock = loop {
            if let Some(lock) = relay::request_lock(&self.paths, &link)? {
                break lock;
            }
            if Instant::now() >= end {
                return Err(refuse("400 Bad Request", "phiên này đang lưu một yêu cầu khác. Khay tệp còn nguyên."));
            }
            waited = true;
            std::thread::sleep(TICK);
            if disconnected(stream) {
                return Ok(());
            }
        };
        let project = if waited {
            let current = Project::find(&self.paths, &self.root)?;
            if !current.share_acknowledged || current.workspace_id != project.workspace_id {
                return Err(refuse("400 Bad Request", "Quyền chia sẻ đã đổi trong lúc chờ. Chưa gửi."));
            }
            let fresh = relay::link(&self.paths, &current.workspace_id, &request.session, mode)?;
            if fresh.link_id != link.link_id {
                return Err(refuse("400 Bad Request", "Liên kết đã đổi trong lúc chờ. Chưa gửi."));
            }
            link = fresh;
            current
        } else {
            project
        };
        let known = relay::existing(&self.paths, &link, &key.id, &key.payload, &key.legacy)?;
        if let Some(turn) = &known
            && let Some(answer) = &turn.answer
        {
            drop(session_lock);
            let mut reply = Reply::start(stream, &request.model);
            reply.text(answer);
            if reply.intact {
                let _ = relay::shown(&self.paths, &link.link_id, &turn.id);
            }
            reply.finish();
            return Ok(());
        }
        let end = Instant::now() + HOLD_WAIT;
        let hold = loop {
            if let Some(hold) = relay::hold(&self.paths, &link.link_id)? {
                break hold;
            }
            if Instant::now() >= end {
                return Err(refuse(
                    "400 Bad Request",
                    "phiên này còn một lượt đang chờ ChatGPT, có thể ở terminal khác. Không gửi lại, khay tệp còn nguyên.",
                ));
            }
            std::thread::sleep(TICK);
        };
        link = relay::link(&self.paths, &project.workspace_id, &request.session, mode)?;
        let turn = if let Some(turn) = relay::existing(&self.paths, &link, &key.id, &key.payload, &key.legacy)? {
            turn
        } else {
            if self.batch && !link.card_alive() && !relay::can_carry(&self.paths, &link.link_id) {
                return Err(refuse(
                    "400 Bad Request",
                    "phiên này chưa có thẻ NTL đang mở. Mở nó trong TUI trước: ntl open --web, rồi dùng run với --session của phiên đó",
                ));
            }
            crate::modes::check(&self.paths, mode)?;
            if std::env::var("NTL_CONFIRMED").is_ok_and(|list| list.split(',').any(|m| m == mode.name()))
                && let Some(reason) = relay::missing(&self.paths, mode)
            {
                return err("MODE_UNVERIFIED", format!("{reason}. CHƯA được gửi. Chọn lại trong /models."))
                    .map_err(Refusal::from);
            }
            let (text, files) = parts_of(&last["content"])?;
            if is_summary(&text) {
                return Err(refuse(
                    "400 Bad Request",
                    "ntl không tóm tắt phiên: đoạn chat ChatGPT giữ toàn bộ nội dung trước đó",
                ));
            }
            check_attachments(&text)?;
            if let Some(old) = link.turn.as_ref().filter(|_| relay::busy(&link)) {
                // Its OpenCode died without saying so.
                leave_turn(&self.paths, &link, old, project.clone());
            }
            let started = self.start(&link, &key, project.clone(), &text, files)?;
            // Queueing invalidates the previous pairing. Never wait on the old invitation.
            link = relay::link(&self.paths, &project.workspace_id, &request.session, mode)?;
            started
        };
        drop(session_lock);
        if matches!(turn.state, TurnState::Cancelled | TurnState::Expired | TurnState::ReplyMissing) && !turn.left_there() {
            return err("STALE", "lượt này đã kết thúc mà không có câu trả lời để phát lại. Không gửi lại.")
                .map_err(Refusal::from);
        }
        self.waiting.lock().expect("no panic while held").push((link.clone(), turn.clone(), project.clone()));
        let done = if turn.left_there() {
            self.wait_late(stream, request, &link, &turn)
        } else {
            self.wait(stream, request, link, &turn, project)
        };
        self.waiting.lock().expect("no panic while held").retain(|(_, t, _)| t.id != turn.id);
        drop(hold);
        done
    }

    /// The same request again, whose OpenCode died after the chat had got it. Sending it once more would be a second
    /// message, so only the user's own words do that.
    fn wait_late(&self, stream: &mut TcpStream, request: &Request, link: &Link, turn: &Turn) -> Result<(), Refusal> {
        let mut reply = Reply::start(stream, &request.model);
        reply.note("KHÔNG GỬI LẠI: đoạn chat đã nhận đúng yêu cầu này trước khi OpenCode dừng. Đang chờ câu trả lời của nó.");
        let mut quiet = Instant::now();
        loop {
            let now = relay::load(&self.paths, &link.link_id).and_then(|l| l.turn).filter(|t| t.id == turn.id);
            if let Some(answer) = now.as_ref().and_then(|t| t.answer.as_ref()) {
                reply.text(answer);
                if reply.intact {
                    let _ = relay::shown(&self.paths, &link.link_id, &turn.id);
                }
                break;
            }
            if !now.is_some_and(|t| t.may_still_come()) {
                reply.note(
                    "ChatGPT không nộp câu trả lời nào cho yêu cầu này. Việc đã làm: /ntl-report. Gõ lại nếu muốn hỏi lần nữa.",
                );
                break;
            }
            if quiet.elapsed() >= KEEP_ALIVE {
                quiet = Instant::now();
                reply.raw(": ntl\n\n");
            }
            if reply.gone() {
                return Ok(());
            }
            std::thread::sleep(TICK);
        }
        reply.finish();
        Ok(())
    }

    /// Shows what becomes of the turn until it ends one way or another.
    fn wait(
        &self,
        stream: &mut TcpStream,
        request: &Request,
        mut link: Link,
        turn: &Turn,
        project: Project,
    ) -> Result<(), Refusal> {
        // Any carrier receives only a pairing line, not the pending user message.
        let closed = windows() && !browser::is_running(&self.paths);
        let mut carrying = link.offered() || !link.has_card() && !closed && relay::carry(&self.paths, &link.link_id)?;
        let mut coded = false;
        let mut warned_pair = false;
        let mut reopening = !link.has_card()
            && !carrying
            && link.mode == WebMode::Auto
            && windows()
            && relay::could_carry(&self.paths, &link.link_id);
        let code = if link.has_card() || carrying || reopening {
            None
        } else {
            Some(relay::new_code(&self.paths, &link.link_id, windows())?)
        };
        let store = Store { paths: &self.paths, project: project.clone() };
        let mut work = Work::of(store.load(&turn.task_id).ok().as_ref());
        let began = work.clone();
        // The turn was made a moment ago, so its skill is news.
        work.skill = None;
        let mut lost = Lost { asked: now(), told: link.has_card() && !link.card_alive(), ..Lost::default() };
        let mut reply = Reply::start(stream, &request.model);
        if link.mode == WebMode::Think {
            reply.note(
                "WAITING_FOR_THINK: cầu nối hiện không xác minh được Think cho đúng tin. Ghép thẻ không bật Think. \
                Yêu cầu và tệp vẫn nằm trên máy; không tự gửi bằng Auto. Bạn có thể hủy rồi chủ động chọn Auto trong /models.",
            );
        } else {
            reply.note("AUTO_DEFAULT_REQUESTED: dùng chế độ mặc định của web; chế độ thực UNKNOWN.");
        }
        if carrying {
            reply.note("ĐANG GHÉP: thẻ điều phối chỉ gửi mã ghép vào đoạn chat riêng. Yêu cầu vẫn nằm trên máy.");
        } else if reopening {
            reply.note("ĐANG MỞ LẠI cửa sổ ChatGPT của NTL để tìm thẻ có thể ghép một đoạn chat riêng.");
        } else if let Some(code) = code {
            let others = relay::paired(&self.paths, &link.workspace_id, link.mode).len();
            reply.note(&starter(&link, &code, others, windows()));
        } else if lost.told {
            reply.note(
                "ĐANG NỐI LẠI đoạn chat đã ghép của phiên này. Yêu cầu còn ở trên máy, sẽ tự gửi một lần khi thẻ NTL trở lại.",
            );
        } else if relay::load(&self.paths, &link.link_id).is_some_and(|l| l.chat_may_be_busy()) {
            reply.note(
                "QUEUED. Lượt trước đã hủy trên máy (LOCAL_CANCELLED). ChatGPT có thể vẫn đang trả lời nó \
                 (REMOTE_CANCEL_UNKNOWN). Bấm Dừng trên web nếu cần, rồi bấm nút trong thẻ NTL. Yêu cầu này sẽ được gửi sau đó.",
            );
        }
        if tunnel::other_build(&self.paths) {
            reply.note(
                "TUNNEL ĐANG CHẠY BẢN NTL KHÁC, vì một phiên khác còn dùng nó. Phần mới có thể chưa có tác dụng. Xong phiên kia, chạy: ntl tunnel start",
            );
        }
        if !turn.files.is_empty() {
            let files = attach::listed(&turn.files);
            reply.note(&format!("TỆP GỬI KÈM, đúng thứ tự ChatGPT được báo:\n{files}"));
        }
        if let Some(base) = store.load(&turn.task_id).ok().and_then(|t| store.left_behind(&t)) {
            reply.note(&format!(
                "VIỆC NÀY LÀM TRÊN COMMIT CŨ {base}: cây chính đã có commit mới, còn bản vá trước của phiên chưa được đưa vào, nên ChatGPT không \
                 thấy phần mới. Đưa bản vá vào: /ntl-take. Bắt đầu lại từ commit mới: thoát, rồi ntl go {} --new",
                link.mode.name()
            ));
        }
        // Of the turn before, whose connection broke before the answer was on it.
        if let Some(unseen) = link.last_answer().filter(|a| a.shown_at.is_none() && a.turn_id != turn.id) {
            reply.note(&format!(
                "CÓ CÂU TRẢ LỜI CHƯA HIỆN của yêu cầu trước{}. Xem lại, không tốn lượt: /ntl-report",
                if unseen.late { ", ChatGPT nộp muộn" } else { "" }
            ));
        }
        let first = !link.has_card();
        let mut stage = TurnState::Queued;
        let mut opened = 0;
        let mut told = None;
        let mut queued = false;
        let mut reminded = false;
        let mut quiet = Instant::now();
        loop {
            let Some(current) = relay::load(&self.paths, &link.link_id) else {
                self.stop(&link, turn, project);
                reply.note("Tài khoản đã đổi trong lúc chờ, lượt này bị hủy.");
                break;
            };
            link = current;
            let state = link.turn.as_ref().filter(|t| t.id == turn.id).map(|t| (t.state, t.answer.clone()));
            let taken = link.turn.as_ref().map_or(0, Turn::changed_at);
            match state {
                Some((TurnState::Answered, Some(answer))) => {
                    // The user can exit as soon as the first answer byte reaches the TUI.
                    // Save the resume target before that point, independently of the shown receipt.
                    let _ = resume::remember(&self.paths, &link);
                    fault("answered");
                    // One piece, because that is how it arrived.
                    reply.text(&answer);
                    if reply.intact {
                        let _ = relay::shown(&self.paths, &link.link_id, &turn.id);
                    }
                    if let Some(turn) = link.turn.as_ref().filter(|t| t.viewed.len() < t.files.len()) {
                        let missed: Vec<Value> =
                            turn.files.iter().filter(|f| !turn.viewed.iter().any(|v| f["id"] == *v)).cloned().collect();
                        reply.text("\n\n");
                        reply.note(&format!(
                            "ChatGPT CHƯA MỞ các tệp sau, đừng tin lời nói về chúng:\n{}",
                            attach::listed(&missed)
                        ));
                    }
                    if reply.intact
                        && link.turn.as_ref().is_some_and(|t| t.files.iter().all(|f| t.viewed.iter().any(|v| f["id"] == *v)))
                        && crate::settings::load(&self.paths).hands_free
                        && let Err(e) = began.promote(&store, &turn.task_id, &link.session)
                    {
                        reply.note(&format!("Không tự áp dụng [{}]. Xem /ntl-report.", e.code));
                    }
                    if let Some(result) = began.result(&store, &turn.task_id, &link.session) {
                        reply.text("\n\n");
                        let (seconds, sent) = link.turn.as_ref().map_or((0, 0), |t| (t.took(), t.times_sent()));
                        reply.note(&format!(
                            "{result}\nThời gian: {seconds} giây, kể cả lúc chờ. Tin ntl thấy đoạn chat nhận cho yêu cầu này: {sent}"
                        ));
                    }
                    if link.turn.as_ref().is_some_and(Turn::via_mcp) {
                        reply.note("Auto: đã nhận kết quả qua MCP trong lượt ghép. Không gửi thêm tin. Chế độ thực UNKNOWN.");
                    } else if link.turn.as_ref().is_some_and(|t| t.carried) {
                        reply.text("\n\n");
                        reply.note(
                            "Lượt này chạy trong một đoạn chat riêng, đứng đầu danh sách của ChatGPT. Hỏi tiếp cứ gõ ở đây: ntl gửi kèm lịch sử \
                             của việc này. Chế độ do trang quyết định, ntl ghi UNKNOWN.",
                        );
                    } else if first && !resume::chat_saved(&self.paths, &link) {
                        reply.text("\n\n");
                        reply.note(
                            "ĐÃ GHÉP. Một lần cho phiên này: trong cửa sổ ChatGPT bấm Ctrl+L, Ctrl+C rồi gõ /ntl-chat ở đây. Lần sau thẻ vắng, \
                             ntl tự mở đúng đoạn chat đó.",
                        );
                    }
                    break;
                }
                Some((TurnState::ReplyMissing, _)) => {
                    reply.note(MISSING);
                    if let Some(result) = began.result(&store, &turn.task_id, &link.session) {
                        reply.note(&result);
                    }
                    break;
                }
                None | Some((TurnState::Answered | TurnState::Cancelled | TurnState::Expired, _)) => {
                    reply.note("Lượt này đã bị hủy hoặc hết hạn.");
                    break;
                }
                Some((state @ (TurnState::NeedsClick | TurnState::DeliveryUnknown), _)) if told != Some(state) => {
                    told = Some(state);
                    reply.note(if link.turn.as_ref().is_some_and(Turn::via_mcp) {
                        "Đang chờ biên nhận MCP từ đoạn chat đã ghép. Chưa rõ kết quả giao việc; không gửi lại."
                    } else if state == TurnState::NeedsClick {
                        "USER_ACTION_REQUIRED: ChatGPT không nhận tin tự động. Bấm nút Gửi trong thẻ NTL ở cửa sổ trình duyệt."
                    } else {
                        "DELIVERY_UNKNOWN: không rõ đoạn chat đã nhận yêu cầu chưa, nên ntl không gửi lại. Xem đoạn chat: nếu yêu cầu \
                         đã có ở đó thì cứ chờ. Nếu không, bấm Esc rồi gõ lại."
                    });
                }
                Some((TurnState::Queued | TurnState::WaitingForThink, _)) => {
                    let mut nobody = std::mem::replace(&mut carrying, link.offered()) && !carrying && !link.has_card();
                    if link.pairing_uncertain() && !std::mem::replace(&mut warned_pair, true) {
                        reply.note("DELIVERY_UNKNOWN: chưa rõ tin ghép có tới không. Không gửi lại; yêu cầu vẫn ở máy.");
                    }
                    if reopening {
                        carrying = relay::carry_since(&self.paths, &link.link_id, lost.asked + 1)?;
                        reopening = !carrying && now() < lost.asked + REOPEN_S;
                        nobody = !carrying && !reopening;
                    }
                    // Later a card may be there after all, for example once the screen is unlocked. Not after one was refused.
                    let again = coded && !carrying && !link.has_card() && link.turn.as_ref().is_some_and(relay::Turn::untouched);
                    if again && !(windows() && !browser::is_running(&self.paths)) {
                        carrying = relay::carry(&self.paths, &link.link_id)?;
                    }
                    if nobody && !std::mem::replace(&mut coded, true) {
                        let code = relay::new_code(&self.paths, &link.link_id, windows())?;
                        reply.note(
                            "Chưa xác nhận ghép tự động. Chưa có gì được gửi ngoài mã ghép; bạn không phải gõ lại yêu cầu.",
                        );
                        reply.note(&starter(&link, &code, 0, windows()));
                    }
                    for news in lost.news(&self.paths, &link) {
                        reply.note(&news);
                    }
                    if !queued
                        && link.card_alive()
                        && let Some(running) = relay::place(&self.paths, &link.link_id)
                    {
                        queued = true;
                        reply.note(&format!(
                            "XẾP HÀNG: {running} yêu cầu khác của hồ sơ này đang ở ChatGPT. Yêu cầu này tự gửi khi tới lượt. Đổi giới hạn: ntl settings parallel 3"
                        ));
                    }
                }
                Some((TurnState::Delivered, _)) => {
                    if !lost.handed && link.taker_heard().is_some_and(|at| now() >= at + resume::GRACE_S) {
                        lost.handed = true;
                        reply.note(
                            "ĐANG CHỜ ĐOẠN CHAT NHẬN: thẻ đã cầm yêu cầu nhưng chưa báo lại. Xem cửa sổ ChatGPT của NTL: có thể nó \
                             đang hỏi bạn cho phép gửi, hoặc đoạn chat vừa đóng thì mở lại. ntl không tự gửi lần nữa.",
                        );
                    }
                }
                Some((TurnState::Sent | TurnState::Started, _)) => {
                    let current = link.turn.as_ref().map_or(stage, |t| t.state);
                    if std::mem::take(&mut lost.told) {
                        reply.note("ĐÃ NỐI LẠI. Đoạn chat đã nhận yêu cầu.");
                    } else if stage == TurnState::Queued {
                        let new = link.turn.as_ref().is_some_and(|t| t.carried);
                        reply.note(if new {
                            "ĐÃ GỬI vào đoạn chat mới."
                        } else {
                            "ĐÃ GỬI: đoạn chat đã nhận yêu cầu."
                        });
                    }
                    if current == TurnState::Started && stage != current {
                        reply.note("CHATGPT ĐANG LÀM: đã gọi tool của ntl.");
                    }
                    stage = current;
                    if let Some(t) = link.turn.as_ref().filter(|t| t.viewed.len() > opened) {
                        opened = t.viewed.len();
                        reply.note(&format!("ĐÃ MỞ TỆP: {opened}/{}", t.files.len()));
                    }
                    if let Ok(task) = store.load(&turn.task_id) {
                        for news in work.news(&task) {
                            reply.note(&news);
                        }
                        let silent = now() >= store.last_event(&turn.task_id).max(taken) + UNSENT_S;
                        if silent
                            && task.status == Status::Done
                            && let Some(result) = began.result(&store, &turn.task_id, &link.session)
                            && relay::reply_missing(&self.paths, &link.link_id, &turn.id)?
                        {
                            store.end_web_turn(&turn.task_id)?;
                            reply.note(MISSING);
                            if let Some(note) = relay::attachment_diagnostic(&store, turn) {
                                reply.note(note);
                            }
                            reply.note(&result);
                            break;
                        }
                        // A long test says nothing while it runs, and is no reason to give up.
                        if task.status == Status::Testing {
                            relay::started(&self.paths, &link)?;
                        }
                        if silent && !std::mem::replace(&mut reminded, true) {
                            reply.note(REMIND);
                        }
                    }
                }
                _ => {}
            }
            // ChatGPT's tool calls move it, see `relay::started`.
            if now() >= link.turn.as_ref().filter(|t| t.id == turn.id).map_or(turn.deadline, |t| t.deadline) {
                let result = began.result(&store, &turn.task_id, &link.session);
                if relay::expire(&self.paths, &link.link_id, &turn.id).unwrap_or(true) {
                    let _ = store.cancel(Some(&turn.task_id), Some(&link.session));
                }
                reply.note(
                    "EXPIRED: hết thời gian chờ. Lượt đã đóng và sẽ không tự gửi lại. Xem cửa sổ ChatGPT: nếu trang báo hết hạn mức \
                     thì đây là LIMIT_REACHED. ntl không đọc được trang nên chỉ ghi UNKNOWN, và không tự đổi chế độ.",
                );
                if let Some(result) = result {
                    reply.note(&result);
                }
                break;
            }
            if quiet.elapsed() >= KEEP_ALIVE {
                quiet = Instant::now();
                reply.raw(": ntl\n\n");
            }
            if reply.gone() {
                // Esc in OpenCode closes the connection.
                self.stop(&link, turn, project);
                return Ok(());
            }
            std::thread::sleep(TICK);
        }
        reply.finish();
        Ok(())
    }

    /// Gives the request to the session's task and puts the message for ChatGPT in the relay.
    fn start(&self, link: &Link, key: &RequestKey, project: Project, text: &str, files: Vec<attach::Input>) -> Res<Turn> {
        // First, because a file that cannot go must not leave half a task behind.
        let mut media = attach::prepare(files)?;
        let mut store = Store { paths: &self.paths, project };
        let session = Some(link.session.as_str());
        self.clear_up(link, &store)?;
        let turn_id = random_hex(6)?;
        media.extend(attach::reserve(&self.paths, link, &turn_id, &media)?);
        fault("reserved");
        let mut task_id = None;
        let made = self.make(link, key, &mut store, text, &media, &turn_id, &mut task_id);
        match &made {
            // The turn exists, and with it the files are gone from the tray whatever happens to this process now.
            Ok(_) => {
                fault("queued");
                let _ = attach::finish(&self.paths, &link.session);
            }
            Err(_) => {
                if let Some(task_id) = &task_id {
                    let _ = store.cancel(Some(task_id), session);
                }
                relay::end_handover(&self.paths, &link.link_id);
            }
        }
        made
    }

    /// Closes the task of a request whose host died before its turn existed. ChatGPT never heard of it, and while its
    /// token stood no other request of the session could begin.
    fn clear_up(&self, link: &Link, store: &Store) -> Res<()> {
        attach::finish(&self.paths, &link.session)?;
        // This process holds the link, so whoever wrote the note is gone.
        if let Some((left, _)) = relay::handover(&self.paths, &link.link_id) {
            match &left.task_id {
                Some(task_id) => drop(store.cancel(Some(task_id), Some(&link.session))?),
                // It may have died right after the task began, before the note could name it.
                None => {
                    let mine = |t: &&Task| t.oc_session.as_ref() == Some(&link.session) && t.requested_mode == link.mode;
                    for task in store.tasks().iter().filter(mine).filter(|t| t.status.active()) {
                        if relay::of_task(&self.paths, &task.task_id).is_none() {
                            store.cancel(Some(&task.task_id), Some(&link.session))?;
                        }
                    }
                }
            }
            relay::end_handover(&self.paths, &link.link_id);
        }
        Ok(())
    }

    /// Everything between the files set aside and the turn. `task` names what has to be closed if this fails.
    #[allow(clippy::too_many_arguments)]
    fn make(
        &self,
        link: &Link,
        key: &RequestKey,
        store: &mut Store,
        text: &str,
        media: &[attach::Media],
        turn_id: &str,
        task: &mut Option<String>,
    ) -> Res<Turn> {
        let session = Some(link.session.as_str());
        // Each mode of a session is a chat of its own, so it has a task, a worktree and a history of its own as well.
        let mine = store
            .tasks()
            .into_iter()
            .find(|t| {
                t.oc_session.as_deref() == session
                    && t.channel == Channel::WebMcp
                    && t.requested_mode == link.mode
                    && t.worktree.is_dir()
            })
            .filter(|t| !store.behind(t));
        // Everything a chat needs to know, unless this one goes to a chat that has seen the work before it.
        let whole = mine.is_none() || !link.card_alive();
        let started = match mine {
            Some(task) => store.follow(text, Some(link.mode), whole, Some(&task.task_id), session)?,
            None => store.start(StartOptions {
                request: text.into(),
                channel: Channel::WebMcp,
                mode: Some(link.mode),
                files: vec![],
                // `ntl open --web` does not start before the user agreed to what may be shared.
                confirmed: store.project.share_acknowledged,
                oc_session: Some(link.session.clone()),
                rpc_request: None,
            })?,
        };
        let task_id = task.insert(started["task_id"].as_str().unwrap_or("").to_string()).as_str();
        let tray = media.iter().filter(|m| m.tray).map(|m| m.id.clone()).collect();
        relay::hand_over(&self.paths, link, turn_id, tray, Some(task_id))?;
        fault("task-open");
        let packet = std::fs::read_to_string(started["packet"].as_str().unwrap_or("")).map_err(io("packet"))?;
        let sent = attach::store(&self.paths, &store.dir(task_id).join("attach"), media)?;
        fault("stored");
        broken("queue")?;
        // ChatGPT's own words of the last request it finished here. One that was called off has none to offer.
        let before = link.last_answer().filter(|a| a.task_id == task_id).map(|a| a.text.as_str());
        let packet = format!("{packet}{}{}", context::answered(before, whole), context::attachments(&sent));
        let new = relay::NewTurn { id: turn_id.into(), key: &key.id, message_sha256: &key.payload, task_id, files: sent };
        relay::queue(&self.paths, &link.link_id, new, |token| context::web_message(&packet, token))
    }

    /// The relay first, so a late answer is refused; then the task, which stops its test and drops its token.
    fn stop(&self, link: &Link, turn: &Turn, project: Project) {
        stop_turn(&self.paths, link, turn, Some(project));
    }
}

/// Only the user can tell from here whether the answer is in the chat already, and ntl never posts a second message.
const REMIND: &str = "ChatGPT im lặng đã 90 giây. Xem cửa sổ ChatGPT của NTL: nếu nó đã viết xong câu trả lời ở đó, gõ vào \
                      đúng đoạn chat ấy: Gọi submit_reply với câu trả lời vừa viết. Nếu nó còn đang làm thì cứ chờ.";
const MISSING: &str = "THIẾU LỜI GPT (REPLY_MISSING): việc đã xong và test đạt, nhưng câu trả lời không về tới đây. Lời giải thích, nếu có, \
                       nằm trong đoạn chat ở cửa sổ ChatGPT của NTL. Nếu ChatGPT nộp muộn, xem bằng /ntl-report. Kết quả dưới đây do ntl \
                       ghi trên máy, không phải lời của ChatGPT.";

fn windows() -> bool {
    std::env::var_os(WINDOWS).is_some()
}

/// `others` are paired sessions of the same project and mode. Going on there is another command, never done silently.
fn starter(link: &Link, code: &str, others: usize, opens: bool) -> String {
    let intro = match (link.has_card(), others) {
        (true, _) => "CẦN GHÉP LẠI: không nối lại được đoạn chat cũ. Mở lại nó thì vẫn chạy tiếp. Nếu nó không còn, ".into(),
        (_, 0) => "Phiên này chưa ghép với đoạn chat nào. ".into(),
        (_, n) => format!(
            "Đây là phiên MỚI, chưa ghép, không biết gì về {n} phiên {0} đã ghép của repo này. Muốn tiếp tục phiên đã ghép: thoát rồi \
             chạy ntl go {0}. Muốn ghép phiên mới này: ",
            link.mode.name()
        ),
    };
    let where_to = if opens {
        "ntl đang mở ChatGPT. Trong một đoạn chat mới với ô soạn trống, tự nhập dòng ghép sau rồi gửi một lần"
    } else {
        "Trong cửa sổ ChatGPT của NTL, mở đoạn chat mới với ô soạn trống, tự nhập dòng ghép sau rồi gửi một lần"
    };
    format!(
        "{intro}{where_to}:\n\n`{}`\n\nMã dùng một lần trong 3 phút. Đây chỉ là tin ghép; không nhập lại yêu cầu hoặc bật Think cho tin ghép.",
        relay::pairing_line(code)
    )
}

/// A request that waits for a card which was there before: what the user was told about it so far.
#[derive(Default)]
struct Lost {
    asked: u64,
    /// Said that the chat is being brought back.
    told: bool,
    recovery: Option<(String, u64)>,
    look: bool,
    code: bool,
    /// Said that the card took the request and went quiet.
    handed: bool,
    /// Offered the request to the cards of other chats.
    offered: bool,
}

impl Lost {
    fn news(&mut self, paths: &Paths, link: &Link) -> Vec<String> {
        let mut out = vec![];
        if let Some((how, at)) = link.recovery().filter(|(_, at)| *at + resume::GRACE_S >= self.asked)
            && self.recovery.as_ref().is_none_or(|(h, a)| (h.as_str(), *a) != (how, at))
        {
            self.recovery = Some((how.into(), at));
            out.push(match how {
                // Asked for with /ntl-pair, by a user who knows that the old chat is gone.
                "invite" if link.has_card() => {
                    self.code = true;
                    link.invite().map_or_else(String::new, |code| starter(link, code, 0, true))
                }
                "invite" => "ĐÃ MỞ cửa sổ ghép. Làm theo dòng hướng dẫn ở trên, một lần.".into(),
                "chat" => "ĐANG NỐI LẠI: đã mở đoạn chat đã lưu của phiên này.".into(),
                "wake" => {
                    "ĐANG NỐI LẠI: cửa sổ ChatGPT bị thu nhỏ nên thẻ ngừng chạy. ntl đã đưa nó xuống dưới các cửa sổ khác.".into()
                }
                resume::LOCKED => "MÀN HÌNH ĐANG KHÓA nên cửa sổ ChatGPT không chạy được. Yêu cầu còn trên máy, chưa gửi. Mở khóa thì ntl tự mở lại và gửi.".into(),
                "window" => "ĐANG NỐI LẠI: đã mở lại cửa sổ ChatGPT của NTL với các thẻ lần trước.".into(),
                other => format!("CHƯA MỞ ĐƯỢC cửa sổ ChatGPT: {}", other.strip_prefix(resume::FAILED).unwrap_or(other)),
            });
        }
        if !link.has_card() {
            return out;
        }
        // Only what is heard after the request counts: a machine that slept still looks alive for a while.
        let quiet = now().saturating_sub(link.seen_at().unwrap_or(0).max(self.asked));
        if quiet >= resume::GRACE_S && !self.look {
            (self.look, self.told) = (true, true);
            out.push(if tunnel::configured(paths) && !tunnel::up(paths) {
                "CHỜ THẺ: tunnel đang tắt nên thẻ không gọi tới máy này được. Trong terminal khác, chạy: ntl tunnel start".into()
            } else if link.awaiting_widget() {
                "CHỜ THẺ · PAIRED_WAITING_FOR_WIDGET: đã ghép nhưng thẻ chưa gọi relay_next. Mở đoạn chat NTL vừa ghép trong Brave và cuộn đến thẻ ở cuối. Yêu cầu vẫn ở máy, sẽ tự tiếp tục; không gửi lại.".into()
            } else {
                let save = if resume::chat_saved(paths, link) {
                    String::new()
                } else {
                    " Để lần sau ntl tự mở đúng đoạn chat: chép địa chỉ của nó rồi gõ /ntl-chat".into()
                };
                format!(
                    "CHỜ THẺ: chưa thấy thẻ NTL của phiên này. Trong cửa sổ ChatGPT của NTL, đưa đoạn chat đã ghép lên trước rồi cuộn \
                     tới thẻ NTL ở cuối. ChatGPT chỉ chạy thẻ đang nhìn thấy. Đoạn chat đó không còn thì gõ /ntl-pair để ghép mới ngay.{save}"
                )
            });
        }
        // The host accepted the one-time invitation. A missing widget is not
        // evidence that the chat was lost, so never issue another code for it.
        if link.awaiting_widget() {
            return out;
        }
        if quiet >= CARRY_AFTER_S && !link.card_alive() && !std::mem::replace(&mut self.offered, true) {
            // Refused when the request was written for the old chat and would make no sense in another.
            if relay::carry(paths, &link.link_id).unwrap_or(false) {
                out.push(
                    "Đoạn chat cũ chưa trở lại, nên một thẻ NTL khác đang gửi yêu cầu vào một đoạn chat mới, kèm lịch sử của việc này.".into(),
                );
            }
        }
        if quiet >= REPAIR_S
            && !link.card_alive()
            && !link.offered()
            && (!self.code || link.code_used())
            && let Ok(code) = relay::new_code(paths, &link.link_id, false)
        {
            self.code = true;
            out.push(starter(link, &code, 0, false));
        }
        out
    }
}

fn test_line(id: &str, outcome: Outcome, ms: u64) -> String {
    let word = match outcome {
        Outcome::Passed => "ĐẠT",
        Outcome::Failed => "ĐỎ",
        Outcome::Timeout => "QUÁ GIỜ",
        Outcome::Cancelled => "ĐÃ DỪNG",
    };
    format!("test {id} {word} ({ms} ms)")
}

/// What ntl itself did for a task, to tell the user what is new. Never taken from ChatGPT's words.
#[derive(Clone, Default)]
struct Work {
    status: Option<Status>,
    runs: usize,
    round: u32,
    proposals: usize,
    plan: Vec<String>,
    skill: Option<String>,
}

impl Work {
    fn of(task: Option<&Task>) -> Self {
        task.map_or_else(Self::default, |t| Self {
            status: Some(t.status),
            runs: t.runs.len(),
            round: t.round,
            proposals: t.proposals.len(),
            plan: t.plan.clone(),
            skill: t.skill.clone(),
        })
    }

    fn news(&mut self, task: &Task) -> Vec<String> {
        let new = Self::of(Some(task));
        let mut out = vec![];
        if let Some(skill) = new.skill.as_ref().filter(|s| self.skill.as_ref() != Some(s)) {
            out.push(format!("SKILL: {skill}"));
        }
        if new.plan != self.plan && !new.plan.is_empty() {
            let steps: Vec<String> = new.plan.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect();
            out.push(format!("KẾ HOẠCH của ChatGPT:\n{}", steps.join("\n")));
        }
        for run in task.runs.iter().skip(self.runs) {
            out.push(format!("ĐÃ TEST: {}", test_line(&run.test_id, run.outcome, run.duration_ms)));
        }
        if new.round > self.round {
            out.push("ĐANG SỬA: bản vá đã vào worktree riêng, repo gốc chưa đổi.".into());
        }
        if new.status != self.status {
            match task.status {
                Status::Testing => out.push("ĐANG TEST trong sandbox.".into()),
                Status::NeedsApproval => {
                    let open = task.proposals.iter().filter(|(_, p)| !p.approved && !p.applied);
                    out.extend(open.map(|(hash, p)| {
                        let files: Vec<&str> = p.changes.iter().map(|c| c.path.as_str()).collect();
                        format!(
                            "CẦN DUYỆT bản vá cho {}. Đồng ý thì gõ: /ntl-approve {hash}\nKhông muốn duyệt từng bản trong worktree: chạy một lần ntl init --write auto",
                            files.join(", ")
                        )
                    }));
                }
                _ => {}
            }
        }
        *self = new;
        out
    }

    fn promote(&self, store: &Store, id: &str, session: &str) -> Res<()> {
        let task = store.load(id)?;
        if task.round <= self.round || task.status != Status::Done || store.project.tests.is_empty() {
            return Ok(());
        }
        let report = store.report(Some(id), Some(session))?;
        if report["can_take"] == true
            && let Some(hash) = report["diff_sha256"].as_str()
        {
            store.take_automatically(id, session, hash)?;
        }
        Ok(())
    }

    /// The local evidence that goes under an answer. `None` when this turn only talked.
    fn result(&self, store: &Store, task_id: &str, session: &str) -> Option<String> {
        let task = store.load(task_id).ok()?;
        if (task.runs.len(), task.round, task.proposals.len()) == (self.runs, self.round, self.proposals) {
            return None;
        }
        let word = match task.status {
            Status::Done => "XONG",
            Status::NeedsApproval => "CẦN DUYỆT",
            Status::Failed | Status::Blocked => "LỖI",
            _ => "CHƯA XONG",
        };
        let mut out = vec![format!("{word}: {}", task.reason)];
        let report = match store.report(Some(task_id), Some(session)) {
            Ok(report) => report,
            Err(e) => return Some(format!("{}\nChưa lập được báo cáo: [{}] {}", out[0], e.code, policy::redact(&e.message))),
        };
        let mut seen = vec![];
        for run in task.runs.iter().rev() {
            if !seen.contains(&run.test_id.as_str()) {
                seen.push(&run.test_id);
                let code = run.exit_code.map_or_else(|| "không có".to_string(), |c| c.to_string());
                out.push(format!("Lần cuối, {}, mã thoát {code}", test_line(&run.test_id, run.outcome, run.duration_ms)));
            }
        }
        let files: Vec<&str> = report["changed_files"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if files.is_empty() {
            out.push("Không có tệp nào đổi.".into());
            return Some(out.join("\n"));
        }
        out.push(format!("Tệp đã đổi: {}. Vòng sửa: {}", files.join(", "), task.round.saturating_sub(self.round)));
        out.push(format!("Diff: {}", report["patch_file"].as_str().unwrap_or("")));
        out.push(match (report["patch_in"].as_str(), report["merge"].as_str()) {
            (Some("MAIN_TREE"), _) => "Bản vá: ĐÃ CÓ trong cây chính.".into(),
            (_, Some(merge)) => {
                format!("Bản vá: CÒN Ở WORKTREE, cây chính chưa đổi. Xem /ntl-report. Đưa vào bằng /ntl-take, hoặc: {merge}")
            }
            _ => "Bản vá: CÒN Ở WORKTREE, và CONFLICT với cây chính hoặc task khác. Xem /ntl-report".into(),
        });
        Some(out.join("\n"))
    }
}

/// `/compact` looks like a turn, tools and all, except for the prompt OpenCode writes itself. Automatic compaction is
/// off, so in a version with another prompt this only costs the user who types `/compact` one message.
fn is_summary(text: &str) -> bool {
    ["You MUST use this format for your response", "did not fill in the required summary template"]
        .iter()
        .any(|p| text.contains(p))
}

/// Requests OpenCode makes for itself. Answered here, because each would cost the user a ChatGPT message.
fn housekeeping(body: &Value) -> String {
    let last =
        body["messages"].as_array().and_then(|m| m.last()).and_then(|m| parts_of(&m["content"]).ok()).unwrap_or_default().0;
    match last.split_once("<message>") {
        Some((_, rest)) => {
            let line = rest.trim_start().lines().next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with('<') { "Phiên ChatGPT Web".into() } else { line.chars().take(50).collect() }
        }
        None => "ntl không tóm tắt: đoạn chat ChatGPT giữ toàn bộ nội dung trước đó.".into(),
    }
}

/// A streamed chat completion. Write errors are kept quiet: `gone` finds out that the reader left.
struct Reply<'a> {
    stream: &'a mut TcpStream,
    id: String,
    model: String,
    /// Every write so far was taken by the connection.
    intact: bool,
}

impl<'a> Reply<'a> {
    fn start(stream: &'a mut TcpStream, model: &str) -> Self {
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        let mut reply = Self { stream, id: format!("ntl-{}", now()), model: model.into(), intact: true };
        reply.raw("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");
        reply
    }

    fn raw(&mut self, text: &str) {
        self.intact &= self.stream.write_all(text.as_bytes()).and_then(|()| self.stream.flush()).is_ok();
    }

    fn chunk(&mut self, delta: Value, finish: Option<&str>) {
        let data = json!({"id": self.id, "object": "chat.completion.chunk", "created": now(), "model": self.model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
        self.raw(&format!("data: {data}\n\n"));
    }

    fn text(&mut self, text: &str) {
        self.chunk(json!({"role": "assistant", "content": text}), None);
    }

    /// Words of ntl, marked so nobody takes them for ChatGPT's.
    fn note(&mut self, text: &str) {
        let quoted: String = text.lines().map(|l| format!("> {l}\n")).collect();
        self.text(&format!("> **ntl:**\n{quoted}\n"));
    }

    fn finish(&mut self) {
        self.chunk(json!({}), Some("stop"));
        self.raw("data: [DONE]\n\n");
    }

    fn gone(&mut self) -> bool {
        disconnected(self.stream)
    }
}

fn disconnected(stream: &TcpStream) -> bool {
    let _ = stream.set_nonblocking(true);
    let read = stream.peek(&mut [0u8; 1]);
    let _ = stream.set_nonblocking(false);
    match read {
        Ok(n) => n == 0,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends one raw request to a bridge that has no trusted project behind it.
    fn ask(change: impl FnOnce(String) -> String, body: &Value) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("ntl-host-{}-{port}", std::process::id()));
        let at = |name: &str| dir.join(name).join("ntl");
        let paths = Paths {
            config: at("c"),
            state: at("s"),
            cache: at("h"),
            data: at("d"),
            opencode: dir.join("o"),
            home: dir.clone(),
            profile: "default".into(),
        };
        paths.ensure().unwrap();
        let (modes, waiting) = (vec![WebMode::Auto], Mutex::default());
        let host = Host { paths, root: dir.clone(), token: "right".into(), port, modes, batch: false, waiting };
        let server = std::thread::spawn(move || host.serve(listener.accept().unwrap().0));
        let body = body.to_string();
        let head = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer right\r\n\
             x-opencode-session: ses_a\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all((change(head) + &body).as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        answer
    }

    #[test]
    fn only_opencode_itself_gets_an_answer_and_no_failure_invites_a_repeat() {
        let title = json!({"model": "auto", "messages": [{"role": "user", "content": "<message>\nChào\n</message>"}]});
        let turn = json!({"model": "auto", "tools": [{}], "messages": [{"role": "user", "content": "x"}]});
        let swap = |from: &'static str, to: &'static str| move |head: String| head.replacen(from, to, 1);
        let good = ask(|h| h, &title);
        assert!(good.starts_with("HTTP/1.1 200") && good.contains("Chào") && good.ends_with("data: [DONE]\n\n"), "{good}");
        for (change, status) in [
            (swap("Bearer right", "Bearer wrong"), "401"),
            (swap("Authorization: Bearer right\r\n", ""), "401"),
            (swap("Host: 127.0.0.1", "Host: evil.example"), "403"),
            (swap("Host: ", "Origin: https://chatgpt.com\r\nHost: "), "403"),
            (swap("POST /v1/chat/completions", "GET /v1/models"), "404"),
            (swap("Content-Length: ", "Content-Length: 99999999"), "413"),
            (swap("x-opencode-session", "x-opencode-parent-session-id: ses_b\r\nx-opencode-session"), "400"),
        ] {
            let answer = ask(change, &title);
            assert!(answer.starts_with(&format!("HTTP/1.1 {status} ")), "{status}: {answer}");
        }
        // Refused before any stream begins. OpenCode shows a 400 and does not send the request again.
        let mut other = turn.clone();
        other["model"] = json!("think");
        for body in [&turn, &other] {
            let answer = ask(|h| h, body);
            assert!(answer.starts_with("HTTP/1.1 400 ") && answer.contains("\"message\""), "{answer}");
        }
    }

    #[test]
    fn titles_are_made_here_and_attached_secrets_are_refused() {
        let ask = |text: &str| json!({"messages": [{"role": "user", "content": text}]});
        let title =
            "Here is the first message of the conversation:\n\n<message>\nSửa lỗi cộng\n</message>\n\nReply with only the title.";
        assert_eq!(housekeeping(&ask(title)), "Sửa lỗi cộng");
        assert!(housekeeping(&ask("Summarize the conversation")).starts_with("ntl không tóm tắt"));
        assert!(
            is_summary("You MUST summarize.\n\nYou MUST use this format for your response (you may omit")
                && !is_summary("Tóm tắt giúp tôi")
        );
        assert!(check_attachments("xem <file name=\"src/a.rs\">\nx\n</file>").is_ok());
        for bad in [".env", "/home/x/.ssh/id_ed25519", "config/.env.local"] {
            let e = check_attachments(&format!("a <file name=\"a.rs\"></file> <file name=\"{bad}\">\nx\n</file>")).unwrap_err();
            assert_eq!(e.code, "SECRET", "{bad}");
        }
        let png = json!([{"type": "text", "text": "xem\nAttached file: /home/x/riêng/a.png"}, {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAEC"}}]);
        let (text, files) = parts_of(&png).unwrap();
        assert_eq!((text.as_str(), files[0].bytes.as_slice()), ("xem\nAttached file: a.png", &[0u8, 1, 2][..]));
        for bad in
            [json!([{"type": "image_url"}]), json!([{"type": "image_url", "image_url": {"url": "https://evil.example/a.png"}}])]
        {
            assert_eq!(parts_of(&bad).err().unwrap().code, "SCHEMA", "{bad}");
        }
    }
}
