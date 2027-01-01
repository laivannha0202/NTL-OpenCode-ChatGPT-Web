//! A local admin page: its own process, loopback only, so nothing here can disturb an OpenCode session.
//!
//! A page in another tab can reach 127.0.0.1, so every request has to name the exact host, come from this origin and
//! carry a cookie. A browser gets one by showing a number that the user then types into a terminal: what lets it in never
//! leaves its own cookie, so there is no secret in an address, a command line or a log. A session starts read-only.
//! Changes are a fixed table of commands of this same binary, and every answer is built from a list of allowed fields,
//! never by removing known secrets.
use crate::config::{Paths, Project, valid_profile};
use crate::modes;
use crate::policy;
use crate::relay;
use crate::session::{Status, Store, Task};
use crate::util::{NtlError, Res, atomic_write, clip, err, io, now, private_dir, random_hex, sha256};
use crate::{browser, evidence, profile, tunnel, windows};
use rustix::process::{Pid, Signal, getuid, kill_process, kill_process_group};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{IsTerminal, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PORTS: std::ops::RangeInclusive<u16> = 8787..=8799;
const ASK_TTL_S: u64 = 180;
/// Browsers waiting to be let in at once. One more takes the place of the oldest.
const MAX_ASKING: usize = 5;
const SESSION_TTL_S: u64 = 8 * 3600;
const IDLE_TTL_S: u64 = 3600;
const UNLOCK_S: u64 = 900;
const MAX_CLIENTS: usize = 16;
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;
const REQUEST_LIMIT: Duration = Duration::from_secs(10);
const MAX_DIFF: usize = 256 * 1024;
const MAX_TASKS: usize = 100;
const MAX_EVENTS: usize = 500;

const PAGE: &str = include_str!("dashboard/index.html");
const SCRIPT: &str = include_str!("dashboard/app.js");
const STYLE: &str = include_str!("dashboard/style.css");

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Chạy trang quản trị ở nền và mở nó trong trình duyệt
    Start {
        /// Không mở trình duyệt
        #[arg(long)]
        no_open: bool,
        /// Cổng cố định. Bỏ trống: 8787, hoặc cổng trống kế tiếp đến 8799
        #[arg(long, value_parser = clap::value_parser!(u16).range(1024..))]
        port: Option<u16>,
    },
    /// Trang quản trị có đang chạy không
    Status,
    /// Tắt trang quản trị, mọi phiên đăng nhập mất theo
    Stop,
    /// Mở trang, rồi hỏi con số trang đang hiện để cho đúng trình duyệt đó vào
    Open {
        /// Không mở trình duyệt, tự mở địa chỉ được in ra
        #[arg(long)]
        no_open: bool,
    },
    /// Cho trình duyệt đang hiện con số này vào. Chỉ gõ số bạn tự thấy trên trang
    Allow { number: String },
    #[command(hide = true)]
    Serve {
        #[arg(long)]
        port: Option<u16>,
        /// Only marks the process as the server of this state directory.
        #[arg(long)]
        state: PathBuf,
    },
}

#[derive(Serialize, Deserialize)]
struct Running {
    pid: u32,
    port: u16,
    started_at: u64,
}

/// The user's yes to one number, on its way from a terminal to the server.
#[derive(Serialize, Deserialize)]
struct Allowed {
    number: String,
    expires_at: u64,
    scope: Scope,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct Scope {
    profile: String,
    epoch: String,
}

impl Scope {
    fn of(paths: &Paths) -> Self {
        Self { profile: paths.profile.clone(), epoch: evidence::epoch(paths) }
    }
}

/// A browser that shows its number and waits.
struct Asking {
    /// Hash of a cookie only that browser has.
    cookie_sha256: String,
    number: String,
    expires_at: u64,
    scope: Scope,
}

/// One dashboard serves every profile, so its own files live with the shared ones.
fn state_dir(paths: &Paths) -> PathBuf {
    paths.shared().state
}

fn record_path(paths: &Paths) -> PathBuf {
    state_dir(paths).join("dashboard.json")
}

fn allowed_path(paths: &Paths) -> PathBuf {
    state_dir(paths).join("dashboard.allow")
}

fn log_path(paths: &Paths) -> PathBuf {
    state_dir(paths).join("dashboard.log")
}

/// The server recorded by `start`, if that pid still is that server.
fn running(paths: &Paths) -> Option<(Pid, Running)> {
    let record: Running = serde_json::from_slice(&fs::read(record_path(paths)).ok()?).ok()?;
    let pid = i32::try_from(record.pid).ok()?;
    let args = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<&[u8]> = args.split(|b| *b == 0).collect();
    let state = state_dir(paths);
    let ours =
        args.windows(2).any(|w| w == [&b"dashboard"[..], b"serve"]) && args.contains(&state.as_os_str().as_encoded_bytes());
    let owner = fs::metadata(format!("/proc/{pid}")).ok()?.uid();
    (ours && owner == getuid().as_raw()).then(|| Pid::from_raw(pid)).flatten().map(|pid| (pid, record))
}

fn address(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

fn status(paths: &Paths) -> Value {
    match running(paths) {
        Some((_, r)) => json!({"running": true, "pid": r.pid, "port": r.port, "address": address(r.port),
            "started_at": r.started_at}),
        None => json!({"running": false, "next": "ntl dashboard start"}),
    }
}

/// Held while the server is started or stopped, so two terminals cannot start two.
fn control_lock(paths: &Paths) -> Res<File> {
    let dir = state_dir(paths).join("locks");
    private_dir(&dir)?;
    let path = dir.join("dashboard");
    let file = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path);
    let file = file.map_err(io(path.display()))?;
    file.lock().map_err(io(path.display()))?;
    Ok(file)
}

fn start(paths: &Paths, port: Option<u16>) -> Res<(Running, bool)> {
    let _lock = control_lock(paths)?;
    if let Some((_, record)) = running(paths) {
        if port.is_some_and(|p| p != record.port) {
            return err("STATE", format!("trang đang chạy ở cổng {}. Chạy trước: ntl dashboard stop", record.port));
        }
        return Ok((record, false));
    }
    let _ = fs::remove_file(record_path(paths));
    let state = state_dir(paths);
    let log = OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(log_path(paths));
    let log = log.map_err(io("dashboard.log"))?;
    let exe = std::env::current_exe().map_err(io("current_exe"))?;
    let mut command = Command::new(exe);
    command.args(["dashboard", "serve", "--state"]).arg(&state);
    if let Some(port) = port {
        command.args(["--port", &port.to_string()]);
    }
    command.envs(paths.inherited()).env_remove("NTL_PROFILE");
    command.current_dir("/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log).process_group(0);
    let mut child = command.spawn().map_err(io("ntl dashboard serve"))?;
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some((_, record)) = running(paths).filter(|(_, r)| r.pid == child.id()) {
            return Ok((record, true));
        }
        let ended = !matches!(child.try_wait(), Ok(None));
        if ended || Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            let said = fs::read_to_string(log_path(paths)).unwrap_or_default();
            let why = said.lines().last().unwrap_or("không trả lời trong 10 giây");
            return err("STATE", format!("không chạy được trang quản trị: {why}"));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn stop(paths: &Paths) -> Res<Value> {
    let _lock = control_lock(paths)?;
    let found = running(paths);
    if let Some((pid, _)) = &found {
        let kill = |signal| kill_process(*pid, signal).map_err(|e| io("dừng trang quản trị")(e.into()));
        kill(Signal::TERM)?;
        let end = Instant::now() + Duration::from_secs(5);
        while running(paths).is_some() {
            if Instant::now() >= end {
                kill(Signal::KILL)?;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    for path in [record_path(paths), allowed_path(paths)] {
        let _ = fs::remove_file(path);
    }
    Ok(json!({"running": false, "stopped": found.is_some()}))
}

/// The number alone lets nobody in: it only names which waiting browser the user means.
fn allow(paths: &Paths, number: &str) -> Res<Value> {
    if running(paths).is_none() {
        return err("STATE", "trang quản trị chưa chạy. Chạy: ntl dashboard start");
    }
    let number: String = number.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    if number.len() != 6 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return err("SCHEMA", "cần đúng 6 chữ số đang hiện trên trang");
    }
    let path = allowed_path(paths);
    let active = paths.for_profile(&profile::chosen(&paths.shared()));
    let record = Allowed { number, expires_at: now() + 20, scope: Scope::of(&active) };
    atomic_write(&path, &serde_json::to_vec(&record).expect("serializable"), 0o600)?;
    // The page asks every second; taking the file is its answer.
    let end = Instant::now() + Duration::from_secs(8);
    while path.exists() {
        if Instant::now() >= end {
            let _ = fs::remove_file(&path);
            return err("NOT_FOUND", "không trình duyệt nào đang hiện số này. Tải lại trang rồi gõ số mới");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(json!({"allowed": true}))
}

/// Whether a browser was asked to show it. Never waits for the browser itself.
fn launch(link: &str) -> bool {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return false;
    }
    let mut command = Command::new("xdg-open");
    command.arg(link).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let Ok(mut child) = command.spawn() else { return false };
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

fn open(paths: &Paths, port: u16, show: bool) -> Res<Value> {
    let link = address(port);
    let opened = show && launch(&link);
    let mut result = json!({"address": link, "opened": opened});
    if show && std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        let what = if opened { "Trang đang mở" } else { "Mở địa chỉ này trong trình duyệt" };
        eprint!("{what}: {link}\nTrình duyệt đã đăng nhập thì chỉ cần Enter. Chưa thì gõ 6 chữ số trang đang hiện: ");
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(io("stdin"))?;
        if !line.trim().is_empty() {
            result["allowed"] = allow(paths, line.trim())?["allowed"].clone();
        }
    } else {
        result["next"] = json!("mở địa chỉ này, rồi: ntl dashboard allow <6 chữ số trang đang hiện>");
    }
    Ok(result)
}

pub fn run(paths: &Paths, _project: Res<Project>, command: Cmd) -> Res<Value> {
    match command {
        Cmd::Start { no_open, port } => {
            let (record, started) = start(paths, port)?;
            let mut result = status(paths);
            result["started"] = json!(started);
            let shown = open(paths, record.port, !no_open)?;
            for key in ["opened", "allowed", "next"] {
                result[key] = shown[key].clone();
            }
            Ok(result)
        }
        Cmd::Status => Ok(status(paths)),
        Cmd::Stop => stop(paths),
        Cmd::Open { no_open } => {
            let Some((_, record)) = running(paths) else {
                return err("STATE", "trang quản trị chưa chạy. Chạy: ntl dashboard start");
            };
            open(paths, record.port, !no_open)
        }
        Cmd::Allow { number } => allow(paths, &number),
        Cmd::Serve { port, .. } => serve(paths.shared(), port),
    }
}

// ---------------------------------------------------------------- the server

struct Session {
    scope: Scope,
    created_at: u64,
    seen_at: u64,
    csrf: String,
    unlocked_until: u64,
}

impl Session {
    fn alive(&self) -> bool {
        now() < self.created_at + SESSION_TTL_S && now() < self.seen_at + IDLE_TTL_S
    }

    fn unlocked_s(&self) -> u64 {
        self.unlocked_until.saturating_sub(now())
    }
}

struct Server {
    /// Shared server state. Login, reads and actions are bound to a snapshot of the chosen profile and its generation.
    paths: Paths,
    port: u16,
    /// Keyed by the hash of the cookie.
    sessions: Mutex<HashMap<String, Session>>,
    /// Oldest first.
    asking: Mutex<Vec<Asking>>,
    clients: AtomicUsize,
}

fn serve(paths: Paths, port: Option<u16>) -> Res<Value> {
    let ports = port.map_or(PORTS, |p| p..=p);
    let bound = ports.clone().find_map(|p| Some((TcpListener::bind(("127.0.0.1", p)).ok()?, p)));
    let Some((listener, port)) = bound else {
        return err("BUSY", format!("không còn cổng trống từ {} đến {}", ports.start(), ports.end()));
    };
    let record = Running { pid: std::process::id(), port, started_at: now() };
    atomic_write(&record_path(&paths), &serde_json::to_vec(&record).expect("serializable"), 0o600)?;
    let server =
        Arc::new(Server { paths, port, sessions: Mutex::default(), asking: Mutex::default(), clients: AtomicUsize::new(0) });
    for mut stream in listener.incoming().flatten() {
        let _ = stream.set_write_timeout(Some(REQUEST_LIMIT));
        if server.clients.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
            server.clients.fetch_sub(1, Ordering::SeqCst);
            Reply::error(503, "BUSY", "quá nhiều kết nối cùng lúc").send(&mut stream);
            continue;
        }
        let server = server.clone();
        std::thread::spawn(move || {
            // Dropped even if a handler panics, so a bug cannot use up the slots.
            let _slot = Slot(&server.clients);
            let reply = match Request::read(&mut stream) {
                Ok(request) => server.answer(&request),
                Err(reply) => reply,
            };
            reply.send(&mut stream);
        });
    }
    err("IO", "máy chủ cục bộ đã ngừng nhận kết nối")
}

struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn param(&self, name: &str) -> Option<&str> {
        self.query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v)
    }

    /// Bounded in size, and in time as a whole: a client sending one byte at a time gets no more than the limit.
    fn read(stream: &mut TcpStream) -> Result<Self, Reply> {
        let end = Instant::now() + REQUEST_LIMIT;
        let broken = || Reply::error(400, "SCHEMA", "yêu cầu bị ngắt");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let (mut bytes, mut chunk) = (vec![], [0u8; 4096]);
        let mut more = |bytes: &mut Vec<u8>| match stream.read(&mut chunk) {
            Ok(n) if n > 0 && Instant::now() < end => {
                bytes.extend_from_slice(&chunk[..n]);
                Ok(())
            }
            _ => Err(broken()),
        };
        let head_end = loop {
            let found = bytes.windows(4).position(|w| w == b"\r\n\r\n");
            if found.unwrap_or(bytes.len()) > MAX_HEAD {
                return Err(Reply::error(431, "LIMIT", "header quá lớn"));
            }
            if let Some(at) = found {
                break at;
            }
            more(&mut bytes)?;
        };
        let head = std::str::from_utf8(&bytes[..head_end]).map_err(|_| broken())?;
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or("").split(' ');
        let (Some(method), Some(target), Some("HTTP/1.1" | "HTTP/1.0")) = (first.next(), first.next(), first.next()) else {
            return Err(broken());
        };
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let headers =
            lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
        let mut request = Self { method: method.into(), path: path.into(), query: query.into(), headers, body: Vec::new() };
        let length = match request.header("content-length") {
            None => 0,
            Some(v) => v.parse::<usize>().map_err(|_| broken())?,
        };
        if length > MAX_BODY || request.header("transfer-encoding").is_some() {
            return Err(Reply::error(413, "LIMIT", "thân yêu cầu quá lớn"));
        }
        let mut body = bytes.split_off(head_end + 4);
        while body.len() < length {
            more(&mut body)?;
        }
        body.truncate(length);
        request.body = body;
        Ok(request)
    }
}

struct Reply {
    status: u16,
    kind: &'static str,
    cookie: Option<String>,
    body: Vec<u8>,
}

impl Reply {
    fn json(status: u16, value: &Value) -> Self {
        Self { status, kind: "application/json", cookie: None, body: value.to_string().into_bytes() }
    }

    fn ok(value: Value) -> Self {
        Self::json(200, &value)
    }

    fn error(status: u16, code: &str, message: &str) -> Self {
        Self::json(status, &json!({"error": code, "message": message}))
    }

    fn file(kind: &'static str, text: &str) -> Self {
        Self { status: 200, kind, cookie: None, body: text.as_bytes().to_vec() }
    }

    fn send(&self, stream: &mut TcpStream) {
        let cookie = self.cookie.as_ref().map_or_else(String::new, |c| format!("Set-Cookie: {c}\r\n"));
        let head = format!(
            "HTTP/1.1 {} -\r\nContent-Type: {}; charset=utf-8\r\nContent-Length: {}\r\n{cookie}\
             Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
             img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n\
             X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
             Cross-Origin-Resource-Policy: same-origin\r\nConnection: close\r\n\r\n",
            self.status,
            self.kind,
            self.body.len()
        );
        let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&self.body));
        // Closing with unread input makes the kernel reset the connection and the client lose the answer.
        let _ = stream.shutdown(Shutdown::Write);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let _ = std::io::copy(&mut stream.take(MAX_BODY as u64), &mut std::io::sink());
    }
}

/// The last line of defence for text that is allowed through: known key shapes and chat addresses.
fn scrub(value: &mut Value) {
    match value {
        Value::String(text) => {
            let mut clean = policy::redact(text);
            while let Some(at) = clean.find("chatgpt.com/c/") {
                let id = at + "chatgpt.com/c/".len();
                let end = clean[id..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).map_or(clean.len(), |n| id + n);
                clean.replace_range(at..end, "[đoạn chat]");
            }
            *text = clean;
        }
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::Object(map) => map.values_mut().for_each(scrub),
        _ => {}
    }
}

/// Only the named fields of an object. Anything a later version adds stays on this machine until it is listed.
fn pick(value: &Value, fields: &[&str]) -> Value {
    let kept: Map<String, Value> = fields.iter().filter_map(|f| Some(((*f).to_string(), value.get(f)?.clone()))).collect();
    Value::Object(kept)
}

fn each(list: &Value, fields: &[&str]) -> Vec<Value> {
    list.as_array().into_iter().flatten().map(|v| pick(v, fields)).collect()
}

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn plain_id(id: &str) -> Res<&str> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return err("SCHEMA", "mã không hợp lệ");
    }
    Ok(id)
}

impl Server {
    fn cookie_name(&self) -> String {
        // Cookies ignore ports, so two dashboards of two users of one browser must not overwrite each other.
        format!("ntl_dash_{}", self.port)
    }

    /// The directories of the profile the user chose last, read now: `ntl profile use` may have run since.
    fn active(&self) -> Paths {
        self.paths.for_profile(&profile::chosen(&self.paths))
    }

    fn answer(&self, request: &Request) -> Reply {
        let origin = format!("http://127.0.0.1:{}", self.port);
        if request.header("host") != Some(&origin["http://".len()..]) {
            return Reply::error(403, "UNAUTHORIZED", "tên máy chủ không hợp lệ");
        }
        let api = request.path.starts_with("/api/");
        let site = request.header("sec-fetch-site");
        // `none` is a page the user opened themselves.
        let foreign = request.header("origin").is_some_and(|o| o != origin)
            || site.is_some_and(|s| s != "same-origin" && (api || s != "none"));
        if foreign {
            return Reply::error(403, "UNAUTHORIZED", "chỉ chính trang này được gọi");
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") => Reply::file("text/html", PAGE),
            ("GET", "/app.js") => Reply::file("text/javascript", SCRIPT),
            ("GET", "/style.css") => Reply::file("text/css", STYLE),
            ("POST", "/api/login") => self.login(request),
            _ if api => self.signed_in(request),
            _ => Reply::error(404, "NOT_FOUND", "không có trang này"),
        }
    }

    fn body(request: &Request) -> Result<Value, Reply> {
        let kind = request.header("content-type").and_then(|v| v.split(';').next()).map(str::trim);
        if kind != Some("application/json") {
            return Err(Reply::error(415, "SCHEMA", "cần Content-Type: application/json"));
        }
        serde_json::from_slice(&request.body).map_err(|_| Reply::error(400, "SCHEMA", "thân không phải JSON"))
    }

    fn cookie<'r>(request: &'r Request, name: &str) -> Option<&'r str> {
        let mut all = request.header("cookie")?.split(';').filter_map(|c| c.trim().split_once('='));
        all.find(|(k, _)| *k == name).map(|(_, v)| v)
    }

    /// The first call of a browser gives it a cookie and a number to show. Later ones say whether the user has typed that
    /// number into a terminal, and then turn into a session.
    fn login(&self, request: &Request) -> Reply {
        if let Err(reply) = Self::body(request) {
            return reply;
        }
        let scope = Scope::of(&self.active());
        let session = sha256(Self::cookie(request, &self.cookie_name()).unwrap_or("").as_bytes());
        if self.sessions.lock().expect("no panic while held").get(&session).is_some_and(|s| s.alive() && s.scope == scope) {
            return Reply::ok(json!({"ok": true}));
        }
        let name = format!("{}_ask", self.cookie_name());
        let mine = sha256(Self::cookie(request, &name).unwrap_or("").as_bytes());
        let (Ok(cookie), Ok(csrf)) = (random_hex(32), random_hex(32)) else {
            return Reply::error(500, "IO", "không lấy được số ngẫu nhiên");
        };
        let mut asking = self.asking.lock().expect("no panic while held");
        asking.retain(|a| now() < a.expires_at);
        let Some(at) = asking.iter().position(|a| a.cookie_sha256 == mine && a.scope == scope) else {
            // Two browsers never show the same number, so a yes means exactly one of them.
            let number = std::iter::from_fn(|| u32::from_str_radix(&random_hex(4).ok()?, 16).ok())
                .map(|n| format!("{:06}", n % 1_000_000))
                .find(|n| asking.iter().all(|a| a.number != *n));
            let Some(number) = number else { return Reply::error(500, "IO", "không lấy được số ngẫu nhiên") };
            if asking.len() >= MAX_ASKING {
                asking.remove(0);
            }
            let mut reply = Reply::ok(json!({"waiting": true, "number": number, "expires_in_s": ASK_TTL_S,
                "profile": scope.profile}));
            asking.push(Asking { cookie_sha256: sha256(cookie.as_bytes()), number, expires_at: now() + ASK_TTL_S, scope });
            reply.cookie = Some(format!("{name}={cookie}; HttpOnly; SameSite=Strict; Path=/api/login; Max-Age={ASK_TTL_S}"));
            return reply;
        };
        let path = allowed_path(&self.paths);
        let allowed = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Allowed>(&b).ok());
        let yes = allowed.is_some_and(|a| a.number == asking[at].number && now() < a.expires_at && a.scope == scope);
        // Removing the file is the claim: one yes lets one browser in, once.
        if !yes || fs::remove_file(&path).is_err() {
            let left = asking[at].expires_at.saturating_sub(now());
            return Reply::ok(
                json!({"waiting": true, "number": asking[at].number, "expires_in_s": left, "profile": scope.profile}),
            );
        }
        asking.remove(at);
        drop(asking);
        let mut sessions = self.sessions.lock().expect("no panic while held");
        sessions.retain(|_, s| s.alive() && s.scope == scope);
        let session = Session { scope, created_at: now(), seen_at: now(), csrf, unlocked_until: 0 };
        sessions.insert(sha256(cookie.as_bytes()), session);
        let mut reply = Reply::ok(json!({"ok": true}));
        reply.cookie = Some(format!("{}={cookie}; HttpOnly; SameSite=Strict; Path=/", self.cookie_name()));
        reply
    }

    fn signed_in(&self, request: &Request) -> Reply {
        let name = self.cookie_name();
        let key = sha256(Self::cookie(request, &name).unwrap_or("").as_bytes());
        let ping = request.path == "/api/ping";
        let paths = self.active();
        let scope = Scope::of(&paths);
        let (csrf, unlocked) = {
            let mut sessions = self.sessions.lock().expect("no panic while held");
            let Some(session) = sessions.get_mut(&key).filter(|s| s.alive() && s.scope == scope) else {
                sessions.remove(&key);
                return Reply::error(
                    401,
                    "UNAUTHORIZED",
                    "chưa đăng nhập, phiên đã hết hoặc hồ sơ đã đổi. Tải lại trang để đăng nhập",
                );
            };
            // Tabs share cookies. A tab drawn for another generation must not inherit a freshly signed-in tab's data.
            if request.method == "GET" && request.path != "/api/session" && request.header("x-ntl-csrf") != Some(&session.csrf) {
                return Reply::error(401, "UNAUTHORIZED", "trang không thuộc phiên đang đăng nhập. Tải lại trang");
            }
            // The page asks every few seconds by itself. That is not the user being here.
            if !ping {
                session.seen_at = now();
            }
            (session.csrf.clone(), session.unlocked_s())
        };
        if request.method == "GET" {
            return match request.path.as_str() {
                "/api/ping" => Reply::ok(json!({"ok": true, "unlocked_s": unlocked, "profile": paths.profile})),
                "/api/session" => Reply::ok(json!({"csrf": csrf, "unlocked_s": unlocked, "profile": paths.profile,
                    "version": env!("CARGO_PKG_VERSION")})),
                path => match path.strip_prefix("/api/page/") {
                    Some(page) => self.page(&paths, page, request),
                    None => Reply::error(404, "NOT_FOUND", "không có đường này"),
                },
            };
        }
        if request.method != "POST" {
            return Reply::error(405, "SCHEMA", "chỉ nhận GET và POST");
        }
        let body = match Self::body(request) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        if request.header("x-ntl-csrf") != Some(&csrf) {
            return Reply::error(403, "UNAUTHORIZED", "thiếu hoặc sai mã chống giả mạo. Tải lại trang");
        }
        match request.path.as_str() {
            "/api/logout" => {
                self.sessions.lock().expect("no panic while held").remove(&key);
                let mut reply = Reply::ok(json!({"ok": true}));
                reply.cookie = Some(format!("{name}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"));
                reply
            }
            "/api/unlock" => {
                let until = if body["on"] == true { now() + UNLOCK_S } else { 0 };
                if let Some(session) = self.sessions.lock().expect("no panic while held").get_mut(&key) {
                    session.unlocked_until = until;
                }
                Reply::ok(json!({"unlocked_s": until.saturating_sub(now())}))
            }
            "/api/action" if unlocked == 0 => {
                Reply::error(403, "LOCKED", "trang đang ở chế độ chỉ đọc. Bật công tắc Cho phép thay đổi rồi làm lại")
            }
            "/api/action" => {
                let mut result = match self.action(&paths, &body) {
                    Ok(result) => json!({"ok": true, "result": result}),
                    Err(e) => json!({"ok": false, "error": e.code, "message": e.message}),
                };
                scrub(&mut result);
                Reply::ok(result)
            }
            _ => Reply::error(404, "NOT_FOUND", "không có đường này"),
        }
    }

    fn page(&self, paths: &Paths, page: &str, request: &Request) -> Reply {
        let data = match page {
            "overview" => Ok(overview(paths)),
            "profiles" => call(paths, None, &["profile", "list"]).map(|v| {
                json!({"active": v["active"], "note": v["note"], "profiles": each(&v["profiles"],
                    &["id", "label", "active", "disabled", "login", "tunnel_configured", "tunnel_running", "projects",
                      "sessions", "busy"])})
            }),
            "browser" => Ok(browser_view(paths)),
            "keys" => Ok(pick(&tunnel::status(paths), &["configured", "key_store"])),
            "tunnel" => Ok(tunnel_view(paths)),
            "mcp" => Ok(mcp(paths)),
            "mcp-test" => self_test(paths, request.param("workspace").unwrap_or("")),
            "models" => Ok(json!({"modes": each(&modes::report(paths, None, None)["modes"],
                &["mode", "in_models", "real_answer_at", "mode_seen", "mode_seen_at", "mode_expires_at", "mode_seen_by",
                  "mode_evidence", "account_access", "missing", "next"])})),
            "projects" => Ok(projects_view(paths)),
            "sessions" => Ok(sessions(paths)),
            "task" => task_detail(paths, request.param("task").unwrap_or("")),
            "skills" => skills(paths, request.param("workspace")),
            "skill" => skill(paths, request.param("skill").unwrap_or(""), request.param("workspace")),
            "harness" => Ok(harness(paths)),
            "log" => log(paths, request.param("task")),
            "metrics" => call(paths, None, &["improve", "show", "--all"]).map(|v| {
                pick(
                    &v,
                    &[
                        "metrics",
                        "note",
                        "scope",
                        "keep_days",
                        "tasks",
                        "outcomes",
                        "rounds",
                        "rounds_per_task",
                        "red_green",
                        "repeated_failures",
                        "conflicts",
                        "approvals",
                        "needs_click",
                        "waiting_card",
                        "delivery_unknown",
                        "test_timeouts",
                        "open_rejections",
                        "latency",
                    ],
                )
            }),
            "updates" => updates(paths),
            _ => return Reply::error(404, "NOT_FOUND", "không có trang này"),
        };
        let mut value = data.unwrap_or_else(|e| json!({"error": e.code, "message": e.message}));
        scrub(&mut value);
        Reply::ok(value)
    }

    /// The whole list of what the page can change. Nothing from the request reaches a command line unchecked.
    fn action(&self, paths: &Paths, body: &Value) -> Res<Value> {
        let text = |key: &str| body[key].as_str().unwrap_or("");
        let project = || -> Res<Project> { Project::load_id(paths, plain_id(text("workspace"))?) };
        let profile = || {
            let id = text("profile");
            if valid_profile(id) { Ok(id) } else { err("SCHEMA", "mã hồ sơ không hợp lệ") }
        };
        let run = |args: &[&str], fields: &[&str]| call(paths, None, args).map(|v| pick(&v, fields));
        let in_project = |args: &[&str], fields: &[&str]| call(paths, Some(&project()?.root), args).map(|v| pick(&v, fields));
        const TUNNEL: &[&str] = &["configured", "running", "ready", "stalled", "stopped"];
        const PROFILE: &[&str] =
            &["id", "active", "label", "disabled", "previous", "busy", "cancelled", "tunnel_stopped", "next", "note"];
        const SKILL: &[&str] = &["id", "scope", "state"];
        const BROWSER: &[&str] = &["running", "started", "closed", "next"];
        match text("action") {
            "tunnel.start" => run(&["tunnel", "start"], TUNNEL),
            "tunnel.stop" => run(&["tunnel", "stop"], TUNNEL),
            "tunnel.forget" => run(&["tunnel", "forget"], &["removed"]),
            "browser.open" => run(&["browser", "open"], BROWSER),
            "browser.plugins" => run(&["browser", "open", "--plugins"], BROWSER),
            "browser.close" => run(&["browser", "close"], BROWSER),
            "profile.add" => {
                let label = text("label").trim();
                if label.is_empty() || label.chars().count() > 40 || label.starts_with('-') || label.chars().any(char::is_control)
                {
                    return err("SCHEMA", "tên hồ sơ từ 1 đến 40 ký tự và không bắt đầu bằng dấu -");
                }
                run(&["profile", "add", label], PROFILE)
            }
            "profile.use" if body["cancel_running"] == true => run(&["profile", "use", profile()?, "--cancel-running"], PROFILE),
            "profile.use" => run(&["profile", "use", profile()?], PROFILE),
            "profile.disable" => run(&["profile", "disable", profile()?], PROFILE),
            "profile.enable" => run(&["profile", "enable", profile()?], PROFILE),
            verb @ ("skills.enable" | "skills.disable") => {
                let args = ["skills", verb.trim_start_matches("skills."), skill_id(text("skill"))?];
                if text("workspace").is_empty() { run(&args, SKILL) } else { in_project(&args, SKILL) }
            }
            "project.revoke" => in_project(&["revoke"], &["revoked", "cancelled"]),
            "task.cancel" => in_project(&["cancel", "--task", plain_id(text("task"))?], &["task_id", "cancel", "status"]),
            "task.approve" => in_project(&["approve", sha256_hex(text("hash"))?], &["task_id", "approved"]),
            "task.take" => {
                // The hash of the diff the page showed, so the user approves exactly what they saw.
                let args = ["take", "--task", plain_id(text("task"))?, "--sha", sha256_hex(text("sha"))?, "--yes"];
                in_project(&args, &["task_id", "diff_sha256", "files", "taken", "dry_run"])
            }
            "emergency" => Ok(emergency(&self.paths)),
            _ => err("SCHEMA", "không có thao tác này"),
        }
    }
}

fn sha256_hex(hash: &str) -> Res<&str> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return err("SCHEMA", "hash không hợp lệ");
    }
    Ok(hash)
}

fn skill_id(id: &str) -> Res<&str> {
    let plain = id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if !plain || id.is_empty() || id.len() > 64 || id.starts_with(['-', '.']) {
        return err("SCHEMA", "mã skill không hợp lệ");
    }
    Ok(id)
}

/// How long one command may take. `tunnel start` itself waits up to 40 s for OpenAI.
const COMMAND_LIMIT: Duration = Duration::from_secs(90);

/// This binary as a user would run it, for one profile. No shell, and no argument that was not checked by the caller.
fn call(paths: &Paths, root: Option<&Path>, args: &[&str]) -> Res<Value> {
    // A file rather than a pipe: a browser or tunnel the command leaves running must not keep us reading.
    let out = state_dir(paths).join(format!(".dashboard.{}.out", random_hex(6)?));
    let file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&out);
    let mut file = file.map_err(io(out.display()))?;
    let _ = fs::remove_file(&out);
    let exe = std::env::current_exe().map_err(io("current_exe"))?;
    let mut command = Command::new(exe);
    command.arg("--json");
    if let Some(root) = root {
        command.arg("--root").arg(root);
    }
    command.args(args).envs(paths.inherited()).current_dir("/").process_group(0);
    command.stdin(Stdio::null()).stdout(file.try_clone().map_err(io("stdout"))?).stderr(Stdio::null());
    let mut child = command.spawn().map_err(io("ntl"))?;
    let end = Instant::now() + COMMAND_LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(io("ntl"))? {
            break status;
        }
        if Instant::now() >= end {
            if let Some(group) = Pid::from_raw(child.id().cast_signed()) {
                let _ = kill_process_group(group, Signal::KILL);
            }
            let _ = child.wait();
            return err("BUSY", "lệnh chạy quá 90 giây, đã dừng");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut bytes = vec![];
    std::io::Seek::rewind(&mut file).map_err(io("stdout"))?;
    file.take(4 * 1024 * 1024).read_to_end(&mut bytes).map_err(io("stdout"))?;
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let Some(code) = value["error"].as_str() {
        let message = value["message"].as_str().unwrap_or("").to_string();
        return Err(NtlError { code: known(code), message });
    }
    // Red tests make a command fail and still print its result, which `value` then carries.
    if value.is_null() {
        let name = args.join(" ");
        return err("STATE", format!("ntl {name} không trả kết quả ({status}). Chạy lệnh đó trong terminal để xem"));
    }
    Ok(value)
}

/// `NtlError` carries static codes, so a child's code is mapped back to one.
fn known(code: &str) -> &'static str {
    const CODES: &[&str] = &[
        "BLOCKED",
        "BLOCKED_PERMISSION",
        "BUSY",
        "CONFIG",
        "CONFLICT",
        "EXPIRED",
        "IO",
        "LIMIT",
        "NEEDS_CONFIRM",
        "NOT_FOUND",
        "NOT_TRUSTED",
        "NO_GIT",
        "NO_SANDBOX",
        "PATCH",
        "PATH",
        "POLICY",
        "PROTECTED",
        "RECOVERY",
        "SCHEMA",
        "SECRET",
        "SESSION",
        "STALE",
        "STATE",
        "UNAUTHORIZED",
        "GIT",
    ];
    CODES.iter().find(|c| **c == code).copied().unwrap_or("STATE")
}

// ---------------------------------------------------------------- what the pages show

const BROWSER_FIELDS: &[&str] = &[
    "running",
    "login",
    "account",
    "account_at",
    "sign_in_survived_reopen",
    "custom_mcp",
    "custom_mcp_at",
    "launches",
    "confirmed_by",
    "next",
];

fn browser_view(paths: &Paths) -> Value {
    let status = browser::status(paths);
    let mut view = pick(&status, BROWSER_FIELDS);
    view["lease"] = pick(&status["lease"], LEASE_FIELDS);
    view["screen_lock"] = json!(if windows::locked() { "LOCKED" } else { "UNKNOWN" });
    view
}

const LEASE_FIELDS: &[&str] = &["sessions", "cleanup_after_s", "ownership", "owned_tabs", "cleanup"];

fn updates(paths: &Paths) -> Res<Value> {
    let versions = call(paths, None, &["update", "list"])?;
    let status = crate::update::status(paths)?;
    let mut ntl = pick(
        &status,
        &[
            "status",
            "status_code",
            "auto",
            "active",
            "candidate",
            "last_known_good",
            "last_check",
            "next_check",
            "trigger_available",
        ],
    );
    ntl["source_configured"] = json!(status["source"].is_string());
    Ok(json!({"current": versions["current"], "previous": versions["previous"],
        "versions": each(&versions["versions"], &["version", "sha256", "signature", "staged_at", "current"]),
        "running": env!("CARGO_PKG_VERSION"), "ntl": ntl}))
}

fn tunnel_view(paths: &Paths) -> Value {
    let status = tunnel::status(paths);
    let mut view = pick(&status, &["configured", "running", "live", "ready", "stalled", "polled_at", "openai_answers"]);
    view["lease"] = pick(&status["lease"], LEASE_FIELDS);
    view
}

pub(crate) fn projects(paths: &Paths) -> Vec<Project> {
    let entries = fs::read_dir(paths.config.join("projects")).into_iter().flatten().flatten();
    let mut all: Vec<Project> =
        entries.filter_map(|e| Project::load_id(paths, e.file_name().to_str()?.strip_suffix(".json")?).ok()).collect();
    all.sort_by(|a, b| a.root.cmp(&b.root));
    all
}

/// Every task of the profile with its project, newest first. A task whose project lost its trust is not listed.
fn tasks(paths: &Paths) -> Vec<(Task, Project)> {
    let projects: HashMap<String, Project> = projects(paths).into_iter().map(|p| (p.workspace_id.clone(), p)).collect();
    let entries = fs::read_dir(paths.state.join("tasks")).into_iter().flatten().flatten();
    let mut all: Vec<(Task, Project)> = entries
        .filter_map(|e| serde_json::from_slice::<Task>(&fs::read(e.path().join("state.json")).ok()?).ok())
        .filter_map(|t| {
            let project = projects.get(&t.workspace_id)?.clone();
            Some((t, project))
        })
        .collect();
    all.sort_by(|a, b| (b.0.created_at, &b.0.task_id).cmp(&(a.0.created_at, &a.0.task_id)));
    all
}

fn is_active(status: Status) -> bool {
    !matches!(status, Status::Paused | Status::Done | Status::Failed | Status::Blocked)
}

fn task_line(task: &Task, project: &Project) -> Value {
    // The latest run of each test.
    let mut tests: Vec<Value> = vec![];
    for run in task.runs.iter().rev() {
        if !tests.iter().any(|t| t["id"] == run.test_id.as_str()) {
            tests.push(json!({"id": run.test_id, "outcome": run.outcome, "ms": run.duration_ms}));
        }
    }
    json!({
        "task_id": task.task_id, "workspace_id": task.workspace_id, "root": project.root, "status": task.status,
        "reason": task.reason, "channel": task.channel, "requested_mode": task.requested_mode,
        "confirmed_mode": task.confirmed_mode, "created_at": task.created_at, "round": task.round - task.round_base,
        "max_rounds": project.max_rounds, "tests": tests, "session": task.oc_session.as_deref().map(short),
        "active": is_active(task.status),
        "waiting_approval": task.proposals.values().filter(|p| !p.approved && !p.applied).count(),
    })
}

fn overview(paths: &Paths) -> Value {
    let tasks = tasks(paths);
    let window = browser::status(paths);
    json!({
        "profile": paths.profile, "version": env!("CARGO_PKG_VERSION"),
        "tunnel": tunnel_view(paths), "browser": pick(&window, &["running", "login", "next"]),
        "projects": projects(paths).len(), "cost": "UNKNOWN",
        "tasks_active": tasks.iter().filter(|(t, _)| is_active(t.status)).count(),
        "tasks_waiting_approval":
            tasks.iter().filter(|(t, _)| t.proposals.values().any(|p| !p.approved && !p.applied)).count(),
        "chats_open": relay::describe(paths, None).iter().filter(|l| l["card"] == "open").count(),
        "recent": tasks.iter().take(5).map(|(t, p)| task_line(t, p)).collect::<Vec<_>>(),
    })
}

fn relays(paths: &Paths) -> Vec<Value> {
    let links = relay::describe(paths, None);
    let mut all: Vec<Value> = links
        .iter()
        .map(|l| {
            let mut line = pick(l, &["mode", "workspace_id", "card", "card_seen_at", "chat_saved", "mock", "turn", "remote"]);
            line["session"] = json!(l["session"].as_str().map(short));
            line["mode_facts"] = pick(&l["mode_facts"], &["mode_source", "confirmed_at", "expires_at"]);
            line["mode_evidence"] = pick(
                &l["mode_evidence"],
                &[
                    "requested_mode",
                    "route_mode",
                    "profile_alias",
                    "link_generation",
                    "turn_id",
                    "mode_source",
                    "observation_time",
                    "state_at_dispatch",
                    "send_path",
                    "delivery_state",
                    "backend_identity",
                    "observed_mode",
                    "confirmed_at",
                    "expires_at",
                ],
            );
            line["deadline"] = l["last_turn"]["deadline"].clone();
            line["waits_for"] = l["waits_for"].clone();
            line
        })
        .collect();
    all.reverse();
    all.truncate(MAX_TASKS);
    all
}

fn sessions(paths: &Paths) -> Value {
    let tasks: Vec<Value> = tasks(paths).iter().take(MAX_TASKS).map(|(t, p)| task_line(t, p)).collect();
    json!({"tasks": tasks, "relay": relays(paths)})
}

fn find_task(paths: &Paths, id: &str) -> Res<(Task, Project)> {
    plain_id(id)?;
    match tasks(paths).into_iter().find(|(t, _)| t.task_id == id) {
        Some(found) => Ok(found),
        None => err("NOT_FOUND", "không có task này trong hồ sơ đang dùng"),
    }
}

fn task_detail(paths: &Paths, id: &str) -> Res<Value> {
    let (task, project) = find_task(paths, id)?;
    let mut detail = task_line(&task, &project);
    let proposals: Vec<Value> = task
        .proposals
        .iter()
        .map(|(hash, p)| {
            let changes: Vec<Value> =
                p.changes.iter().map(|c| json!({"path": c.path, "diff": clip(&c.diff, MAX_DIFF / 4)})).collect();
            json!({"hash": hash, "approved": p.approved, "applied": p.applied, "changes": changes})
        })
        .collect();
    detail["proposals"] = json!(proposals);
    // The worktree of a finished task may have been cleaned; the rest of the record still means something.
    match (Store { paths, project }).report(Some(&task.task_id), None) {
        Ok(report) => {
            for key in ["changed_files", "conflicts", "merge_state", "patch_in", "merge", "diff_sha256"] {
                detail[key] = report[key].clone();
            }
            let diff = report["diff"].as_str().unwrap_or("");
            detail["diff"] = json!(clip(diff, MAX_DIFF));
            // Nobody can approve what the page could not show in full.
            let whole = diff.len() <= MAX_DIFF && !policy::has_secret(diff);
            detail["can_take"] = json!(report["can_take"] == true && whole);
            detail["diff_cut"] = json!(!whole);
        }
        Err(e) => detail["diff_error"] = json!(format!("[{}] {}", e.code, e.message)),
    }
    Ok(detail)
}

fn harness(paths: &Paths) -> Value {
    let running: Vec<Value> = tasks(paths)
        .into_iter()
        .filter(|(t, _)| is_active(t.status))
        .take(MAX_TASKS)
        .map(|(task, project)| {
            let mut line = task_line(&task, &project);
            line["tests_allowed"] =
                json!(project.tests.iter().map(|t| json!({"id": t.id, "timeout_s": t.timeout_s})).collect::<Vec<_>>());
            line["plan"] = json!(
                task.proposals
                    .iter()
                    .map(|(hash, p)| json!({"hash": hash, "approved": p.approved,
                "applied": p.applied, "files": p.changes.iter().map(|c| &c.path).collect::<Vec<_>>()}))
                    .collect::<Vec<_>>()
            );
            match (Store { paths, project }).status(Some(&task.task_id), None) {
                Ok(status) => {
                    for key in ["expires_in_s", "mcp_token", "interrupted_write"] {
                        line[key] = status[key].clone();
                    }
                    line["progress"] = pick(&status["progress"], &["state", "steps", "origin"]);
                }
                Err(e) => line["status_error"] = json!(e.message),
            }
            line
        })
        .collect();
    json!({"tasks": running, "parallel": crate::settings::load(paths).parallel})
}

/// Names and outcomes of what ntl did. Never a request, a source line or a model's words.
fn log(paths: &Paths, task: Option<&str>) -> Res<Value> {
    let choices: Vec<Value> = tasks(paths)
        .iter()
        .take(MAX_TASKS)
        .map(|(t, p)| json!({"task_id": t.task_id, "status": t.status, "root": p.root, "created_at": t.created_at}))
        .collect();
    let Some(id) = task else { return Ok(json!({"tasks": choices})) };
    let (task, _) = find_task(paths, id)?;
    let text = fs::read_to_string(paths.state.join("tasks").join(&task.task_id).join("events.jsonl")).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let events: Vec<Value> = lines[lines.len().saturating_sub(MAX_EVENTS)..]
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .map(|e| {
            let mut detail = pick(
                &e["detail"],
                &["id", "outcome", "ms", "generation", "round", "approved", "status", "channel", "requested_mode", "recovery"],
            );
            if let Some(files) = e["detail"]["files"].as_array() {
                detail["files"] = json!(files.iter().filter_map(|f| f["path"].as_str()).collect::<Vec<_>>());
            }
            json!({"at": e["at"], "event": e["event"], "detail": detail})
        })
        .collect();
    Ok(json!({"tasks": choices, "task_id": task.task_id, "events": events}))
}

/// Four questions that are easy to confuse, each answered from its own evidence.
fn mcp(paths: &Paths) -> Value {
    let tunnel = tunnel::status(paths);
    let connected = tunnel["openai_answers"]
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s.as_u64().is_some_and(|s| (200..300).contains(&s))));
    // The newest `ping` any task received, from the record ntl keeps of that run.
    let projects = projects(paths);
    let epoch = evidence::epoch(paths);
    let mut ping: Option<(u64, bool, Option<u64>)> = None;
    for entry in fs::read_dir(paths.state.join("tasks")).into_iter().flatten().flatten() {
        let Ok(bytes) = fs::read(entry.path().join("run.json")) else { continue };
        let run: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        if let Some(at) = run["ping"]["at"].as_u64().filter(|at| *at > 0 && *at <= now())
            && run["account_epoch"] == epoch
            && projects.iter().any(|p| run["workspace_id"] == p.workspace_id)
            && ping.is_none_or(|(old, ..)| at > old)
        {
            ping = Some((at, run["ping"]["mock"] == true, run["expires_at"].as_u64()));
        }
    }
    json!({
        "connected": connected, "ready": tunnel["ready"] == true, "configured": tunnel["configured"],
        "last_ping_at": ping.map(|p| p.0), "last_ping_mock": ping.map(|p| p.1), "last_ping_expires_at": ping.and_then(|p| p.2),
        "projects": projects.iter().map(|p| json!({"workspace_id": p.workspace_id, "root": p.root,
            "write_policy": p.write_policy, "auto_paths": p.auto_paths, "protect_tests": p.protect_tests}))
            .collect::<Vec<_>>(),
    })
}

/// `ntl doctor` starts the MCP server the way the tunnel does and lists its tools.
fn self_test(paths: &Paths, workspace: &str) -> Res<Value> {
    let project = Project::load_id(paths, plain_id(workspace)?)?;
    let report = call(paths, Some(&project.root), &["doctor"])?;
    let check = report["checks"].as_array().into_iter().flatten().find(|c| c["id"] == "mcp.local_stdio");
    Ok(check.map_or_else(
        || json!({"result": "UNKNOWN", "detail": "ntl doctor không chạy phép tự thử cho dự án này"}),
        |c| pick(c, &["result", "detail"]),
    ))
}

fn projects_view(paths: &Paths) -> Value {
    let list: Vec<Value> = projects(paths)
        .iter()
        .map(|p| {
            let tests: Vec<Value> =
                p.tests.iter().map(|t| json!({"id": t.id, "command": t.argv.join(" "), "timeout_s": t.timeout_s})).collect();
            json!({"workspace_id": p.workspace_id, "root": p.root, "write_policy": p.write_policy,
                "auto_paths": p.auto_paths, "protect_tests": p.protect_tests, "protected": p.protected,
                "max_rounds": p.max_rounds, "shared": p.share_acknowledged, "tests": tests})
        })
        .collect();
    json!({"projects": list})
}

const SKILL_FIELDS: &[&str] = &["id", "scope", "version", "state", "description", "needs"];

fn root_of(paths: &Paths, workspace: Option<&str>) -> Res<Option<PathBuf>> {
    workspace.filter(|w| !w.is_empty()).map(|w| Ok(Project::load_id(paths, plain_id(w)?)?.root)).transpose()
}

fn choices(paths: &Paths) -> Vec<Value> {
    projects(paths).iter().map(|p| json!({"workspace_id": p.workspace_id, "root": p.root})).collect()
}

fn skills(paths: &Paths, workspace: Option<&str>) -> Res<Value> {
    let root = root_of(paths, workspace)?;
    let answer = call(paths, root.as_deref(), &["skills", "list"])?;
    Ok(json!({"projects": choices(paths), "skills": each(&answer["skills"], SKILL_FIELDS), "note": answer["note"]}))
}

fn skill(paths: &Paths, id: &str, workspace: Option<&str>) -> Res<Value> {
    let root = root_of(paths, workspace)?;
    let answer = call(paths, root.as_deref(), &["skills", "show", skill_id(id)?])?;
    let mut shown = pick(&answer, SKILL_FIELDS);
    for key in ["triggers", "sha256", "source", "previous", "size"] {
        shown[key] = answer[key].clone();
    }
    shown["body"] = json!(answer["body"].as_str().map(|body| clip(body, MAX_DIFF / 4)));
    Ok(shown)
}

/// Cuts every path from ChatGPT to this machine first, then ends what is running, in every profile.
fn emergency(shared: &Paths) -> Value {
    let others = fs::read_dir(shared.state.join("profiles")).into_iter().flatten().flatten();
    let ids = others.filter_map(|e| e.file_name().into_string().ok()).filter(|id| valid_profile(id));
    let profiles: Vec<Paths> =
        std::iter::once(crate::config::DEFAULT_PROFILE.to_string()).chain(ids).map(|id| shared.for_profile(&id)).collect();
    let (mut stopped, mut cancelled, mut errors) = (vec![], vec![], vec![]);
    for paths in &profiles {
        let tunnel = tunnel::status(paths);
        if tunnel["configured"] == true || tunnel["running"] == true {
            match call(paths, None, &["tunnel", "stop"]) {
                Ok(_) => stopped.push(paths.profile.clone()),
                Err(e) => errors.push(format!("tunnel của hồ sơ {}: {}", paths.profile, e.message)),
            }
        }
    }
    for paths in &profiles {
        for (task, project) in tasks(paths).into_iter().filter(|(t, _)| is_active(t.status)) {
            match (Store { paths, project }).cancel(Some(&task.task_id), None) {
                Ok(_) => cancelled.push(task.task_id),
                Err(e) => errors.push(format!("task {}: {}", task.task_id, e.message)),
            }
        }
    }
    json!({"tunnels_stopped": stopped, "cancelled": cancelled, "errors": errors})
}
