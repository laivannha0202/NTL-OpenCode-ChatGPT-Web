//! Candidate checks never use the active OpenCode profile, repository, network, or background service.
use super::{capture_for, capture_status, offline_flags};
use crate::auth::UNVERIFIED;
use crate::capability::find_program;
use crate::config::{Paths, WebMode};
use crate::util::{Res, atomic_write, err, io, now, private_dir, sha256, sync_dir};
use crate::web_host::{self, PROVIDER};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(8);
const PROBE_LIMIT: Duration = Duration::from_secs(55);
const PROMPT: &str = "ntl-compat-prompt";
const ANSWER: &str = "NTL-COMPAT-STREAM";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const REFUSAL: &str = "NTL-COMPAT-REFUSED";
const TOKEN: &str = "ntl-synthetic-probe-key";

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Stamp {
    canonical_path: PathBuf,
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    fn read(binary: &Path) -> Res<Self> {
        let canonical_path = fs::canonicalize(binary).map_err(io("opencode"))?;
        let m = fs::metadata(&canonical_path).map_err(io("opencode"))?;
        if !m.is_file() || m.mode() & 0o111 == 0 {
            return err(UNVERIFIED, "opencode không phải tệp thực thi");
        }
        Ok(Self {
            canonical_path,
            dev: m.dev(),
            ino: m.ino(),
            size: m.len(),
            mtime: (m.mtime(), m.mtime_nsec()),
            ctime: (m.ctime(), m.ctime_nsec()),
        })
    }
}

fn file_hash(path: &Path) -> Res<String> {
    let mut file = File::open(path).map_err(io("opencode"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 128 * 1024];
    loop {
        let read = file.read(&mut buf).map_err(io("opencode"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn contract() -> String {
    sha256(
        concat!(
            include_str!("opencode_compat.rs"),
            include_str!("../guard.rs"),
            include_str!("../web_host.rs"),
            include_str!("../../plugin/ntl-web/server.ts"),
            include_str!("../../plugin/ntl-web/tui.tsx")
        )
        .as_bytes(),
    )
}

fn base(paths: &Paths) -> PathBuf {
    paths.shared().state.join("opencode-compat")
}

fn snapshots(paths: &Paths) -> PathBuf {
    paths.shared().data.join("opencode-standalone")
}

fn snapshot_path(paths: &Paths, digest: &str) -> Option<PathBuf> {
    (digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| snapshots(paths).join(format!("opencode-{digest}")))
}

fn fallback_record(paths: &Paths) -> Value {
    load(&snapshots(paths).join("last-good.json"))
}

fn snapshot_available(paths: &Paths, record: &Value) -> Option<PathBuf> {
    let digest = record["sha256"].as_str()?;
    let binary = snapshot_path(paths, digest)?;
    (record["contract"] == contract() && matches_stamp(&record["snapshot"], &Stamp::read(&binary).ok()?)).then_some(binary)
}

/// Our supported user installation is a bundled ELF. Its exact bytes have already passed startup, plugin
/// loading and inference transport with **only** the platform `/usr` and its loader visible. Never retain
/// an npm launcher or a binary that still depends on files from its original installation directory.
fn retain_snapshot(paths: &Paths, stamp: &Stamp, record: &Value) -> Res<()> {
    if stamp.canonical_path != paths.home.join(".opencode/bin/opencode") || stamp.size > 512 * 1024 * 1024 {
        return Ok(());
    }
    let mut magic = [0; 4];
    File::open(&stamp.canonical_path).and_then(|mut file| file.read_exact(&mut magic)).map_err(io("opencode ELF"))?;
    if &magic != b"\x7fELF" {
        return Ok(());
    }
    let Some(target) = record["sha256"].as_str().and_then(|digest| snapshot_path(paths, digest)) else { return Ok(()) };
    let saved = fallback_record(paths);
    if snapshot_available(paths, &saved).as_ref() == Some(&target) {
        return Ok(());
    }
    let dir = snapshots(paths);
    private_dir(&dir)?;
    let temp = dir.join(format!(".{}", crate::util::random_hex(10)?));
    let result = (|| {
        fs::copy(&stamp.canonical_path, &temp).map_err(io("copie OpenCode"))?;
        if file_hash(&temp)? != record["sha256"].as_str().unwrap_or("") {
            return err(UNVERIFIED, "OpenCode đổi lúc lưu bản riêng");
        }
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o500)).map_err(io("OpenCode privé"))?;
        File::open(&temp).and_then(|f| f.sync_all()).map_err(io("lưu OpenCode"))?;
        fs::rename(&temp, &target).map_err(io("lưu OpenCode"))?;
        sync_dir(&dir)?;
        let mut snapshot = record.clone();
        snapshot["snapshot"] = json!(Stamp::read(&target)?);
        write(&dir.join("last-good.json"), &snapshot)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn load(path: &Path) -> Value {
    fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn write(path: &Path, value: &Value) -> Res<()> {
    atomic_write(path, &serde_json::to_vec(value).expect("serializable"), 0o600)
}

fn matches_stamp(saved: &Value, stamp: &Stamp) -> bool {
    serde_json::from_value::<Stamp>(saved["binary"].clone()).is_ok_and(|old| old == *stamp)
}

pub fn opencode_status(paths: &Paths) -> Value {
    let dir = base(paths);
    let last = load(&dir.join("candidate.json"));
    let lkg = load(&dir.join("last-compatible.json"));
    let disk = find_program(paths, "opencode").and_then(|path| Stamp::read(&path).ok());
    let status = match &disk {
        None => "NOT_FOUND",
        Some(stamp) if matches_stamp(&last, stamp) && last["contract"] == contract() => {
            last["status"].as_str().unwrap_or("CHECK_REQUIRED")
        }
        _ => "CHECK_REQUIRED",
    };
    // These leases describe only the foreground launches which NTL owns, never a native OpenCode server.
    let running = fs::read_dir(dir.join("running"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = File::open(entry.path()).ok()?;
            match file.try_lock_shared() {
                Err(std::fs::TryLockError::WouldBlock) => Some(load(&entry.path())),
                _ => None,
            }
        })
        .collect::<Vec<_>>();
    let restart_pending =
        disk.as_ref().is_some_and(|stamp| running.iter().any(|r| r["fallback"] == false && !matches_stamp(r, stamp)));
    let fallback = fallback_record(paths);
    let fallback_available = snapshot_available(paths, &fallback).is_some();
    json!({"status": if restart_pending { "RESTART_PENDING" } else { status }, "candidate_status": status,
        "on_disk": disk, "last_check": last, "last_compatible": lkg, "running_protected": running,
        "native": "NATIVE_UNPROTECTED", "native_server": "UNVERIFIED",
        "fallback": if fallback_available { "VERIFIED_PRIVATE_STANDALONE" } else { "NO_VERIFIED_PRIVATE_DISTRIBUTION" },
        "fallback_build": if fallback_available { fallback["probe"]["version"].clone() } else { Value::Null }})
}

pub fn opencode_check(paths: &Paths) -> Res<Value> {
    let Some(binary) = find_program(paths, "opencode") else { return err(UNVERIFIED, "không tìm thấy opencode") };
    check(paths, &binary, true)
}

pub(super) struct Checked {
    stamp: Stamp,
    record: Value,
    fallback: bool,
}

impl Checked {
    pub(super) fn confirm(paths: &Paths, binary: &Path, home: &Path, allow_fallback: bool) -> Res<Self> {
        let record = if binary.is_file() {
            check(paths, binary, false)?
        } else {
            json!({"reason": "không tìm thấy ứng viên OpenCode"})
        };
        if record["status"] == "READY" {
            let stamp = serde_json::from_value(record["binary"].clone())
                .map_err(|_| crate::util::NtlError {
                    code: UNVERIFIED, message: "thiếu dấu vết OpenCode đã kiểm".into()
                })?;
            return Ok(Self { stamp, record, fallback: false });
        }
        if allow_fallback {
            let snapshot = fallback_record(paths);
            if let Some(binary) = snapshot_available(paths, &snapshot) {
                let data = load(&home.join("ntl-opencode-data.json"));
                let fresh = !home.join("data/opencode").exists() && data.is_null();
                if fresh || data["sha256"] == snapshot["sha256"] {
                    // The same build touched this profile last. Do not attempt a schema downgrade.
                    let stamp = Stamp::read(&binary)?;
                    return Ok(Self { stamp, record: snapshot, fallback: true });
                }
            }
        }
        err(
            UNVERIFIED,
            format!(
                "OpenCode INCOMPATIBLE: {}. Không có bản dự phòng đã kiểm khớp dữ liệu; chạy ntl doctor. \
            Chưa gửi lượt và không đổi OpenCode hệ thống",
                record["reason"].as_str().unwrap_or("không kiểm được ứng viên")
            ),
        )
    }

    pub(super) fn program(&self) -> &Path {
        &self.stamp.canonical_path
    }

    pub(super) fn is_fallback(&self) -> bool {
        self.fallback
    }

    pub(super) fn version(&self) -> &Value {
        &self.record["probe"]["version"]
    }

    pub(super) fn about_to_launch(&self, paths: &Paths, home: &Path) -> Res<Running> {
        if Stamp::read(self.program())? != self.stamp {
            return err(UNVERIFIED, "OpenCode vừa đổi trên đĩa; mở lại ntl go để kiểm bản mới");
        }
        let dir = base(paths).join("running");
        private_dir(&dir)?;
        let gate = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(base(paths).join("launch.lock"))
            .map_err(io("opencode launch lock"))?;
        gate.lock().map_err(io("opencode launch lock"))?;
        if opencode_status(paths)["running_protected"]
            .as_array()
            .is_some_and(|running| running.iter().any(|session| session["sha256"] != self.record["sha256"]))
        {
            return err(UNVERIFIED, "RESTART_PENDING: đợi phiên OpenCode NTL bản cũ kết thúc rồi mở lại");
        }
        let profile = home.join("ntl-opencode-data.json");
        if self.fallback && home.join("data/opencode").exists() && load(&profile)["sha256"] != self.record["sha256"] {
            return err(UNVERIFIED, "không chạy bản dự phòng sau khi profile đã được dùng với build khác");
        }
        write(&profile, &json!({"sha256": self.record["sha256"], "version": self.version()}))?;
        let path = dir.join(crate::util::random_hex(10)?);
        let mut file =
            OpenOptions::new().write(true).read(true).create_new(true).mode(0o600).open(&path).map_err(io("opencode running"))?;
        file.lock().map_err(io("opencode running"))?;
        let mut record = json!({"binary": self.stamp, "pid": std::process::id(), "version": self.version(), "fallback": self.fallback,
            "sha256": self.record["sha256"], "server": "standalone", "opened_at": now()});
        record["server_build"] = self.record["probe"]["server_build"].clone();
        let running = Running { path, _file: file.try_clone().map_err(io("opencode running"))? };
        serde_json::to_writer(&mut file, &record).map_err(|e| crate::util::NtlError { code: "IO", message: e.to_string() })?;
        Ok(running)
    }
}

pub(super) struct Running {
    path: PathBuf,
    _file: File,
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn check(paths: &Paths, binary: &Path, retry: bool) -> Res<Value> {
    let dir = base(paths);
    private_dir(&dir)?;
    let candidate = dir.join("candidate.json");
    let key = contract();
    let cached = |stamp: &Stamp, retry: bool| {
        let last = load(&candidate);
        (!retry && matches_stamp(&last, stamp) && last["contract"] == key).then_some(last)
    };
    if let Some(last) = cached(&Stamp::read(binary)?, retry) {
        return Ok(last);
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join("check.lock"))
        .map_err(io("opencode compatibility lock"))?;
    if let Err(e) = lock.try_lock() {
        return match e {
            std::fs::TryLockError::WouldBlock => {
                err(UNVERIFIED, "OpenCode đang được kiểm ở một terminal khác; mở lại sau khi kiểm xong")
            }
            std::fs::TryLockError::Error(e) => Err(io("opencode compatibility lock")(e)),
        };
    }
    let stamp = Stamp::read(binary)?;
    if let Some(last) = cached(&stamp, retry) {
        return Ok(last);
    }
    let hash = file_hash(&stamp.canonical_path)?;
    let result = run_sandbox(&stamp.canonical_path);
    if Stamp::read(binary)? != stamp {
        return err(UNVERIFIED, "OpenCode đổi trong khi kiểm; hãy mở lại để kiểm bản mới");
    }
    let mut record = json!({"binary": stamp, "sha256": hash, "contract": key, "checked_at": now()});
    match result {
        Ok(report) => {
            record["status"] = json!("READY");
            record["probe"] = report;
            if retain_snapshot(paths, &stamp, &record).is_err() {
                record["private_snapshot"] = json!("NOT_RETAINED");
            }
            write(&dir.join("last-compatible.json"), &record)?;
        }
        Err(reason) => {
            record["status"] = json!("INCOMPATIBLE");
            record["reason"] = json!(reason);
        }
    }
    write(&candidate, &record)?;
    Ok(record)
}

fn run_sandbox(binary: &Path) -> Result<Value, String> {
    let ntl = std::env::current_exe().map_err(|_| "không tìm thấy ntl")?;
    let mut c = Command::new("/usr/bin/bwrap");
    c.env_clear()
        .args([
            "--unshare-all",
            "--die-with-parent",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--symlink",
            "usr/bin",
            "/bin",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--dir",
            "/probe",
            "--chdir",
            "/tmp",
            "--ro-bind",
        ])
        .arg(binary)
        .args(["/probe/opencode", "--ro-bind"])
        .arg(ntl)
        .args([
            "/probe/ntl",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--",
            "/probe/ntl",
            "--json",
            "opencode-compat-child",
            "--",
            "/probe/opencode",
        ]);
    let (success, bytes) = capture_status(c, PROBE_LIMIT)?;
    let report: Value = serde_json::from_slice(&bytes).map_err(|_| "kết quả kiểm OpenCode không đúng giao thức")?;
    if !success {
        // The child reports only fixed diagnostics about synthetic data.
        return Err(report["message"].as_str().unwrap_or("OpenCode báo lỗi trong profile tạm").to_owned());
    }
    if report["models"] != json!(["ntl-web/auto", "ntl-web/think"])
        || report["cancel_disconnect"] != true
        || report["trap_control"] != true
        || report["trap_denied"] != true
        || report["guarded_trap_requests"] != 0
        || report["plugin_loaded"] != true
        || report["streaming"] != true
        || report["image_input"] != true
        || report["provider_error_visible"] != true
        || report["server_build"].as_str().is_none()
    {
        return Err(format!("không đạt hợp đồng OpenCode trong profile tạm: {report}"));
    }
    Ok(report)
}

fn oc(binary: &Path, root: &Path, config: &Value) -> Command {
    let home = root.join("home");
    let mut c = Command::new(binary);
    c.current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"));
    offline_flags(&mut c, config.to_string(), false);
    c
}

fn run_oc(binary: &Path, root: &Path, config: &Value, args: &[&str]) -> Res<String> {
    let mut c = oc(binary, root, config);
    c.args(args);
    capture_for(c, LIMIT)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .or_else(|why| err(UNVERIFIED, format!("opencode {} {why}", args[0])))
}

#[derive(PartialEq)]
enum Seen {
    Plugin,
    Trap,
    ForeignPlugin,
    Auto,
    Image,
    Housekeeping,
    Think,
    Stall,
    Disconnect,
    Invalid,
}

fn request(stream: &mut TcpStream, send: &Sender<Seen>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(LIMIT))?;
    stream.set_write_timeout(Some(LIMIT))?;
    let mut read = BufReader::new((&mut *stream).take(256 * 1024));
    let mut line = String::new();
    read.read_line(&mut line)?;
    let path = line.split_ascii_whitespace().nth(1).unwrap_or("").to_owned();
    let mut len = 0usize;
    let mut auth = false;
    let mut session = false;
    loop {
        line.clear();
        if read.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                len = value.trim().parse().unwrap_or_default();
            }
            if name.eq_ignore_ascii_case("authorization") {
                auth = value.trim().strip_prefix("Bearer ") == Some(TOKEN);
            }
            if name.eq_ignore_ascii_case("x-opencode-session") {
                session = value.trim().starts_with("ses_");
            }
        }
    }
    if len > 128 * 1024 {
        return Ok(());
    }
    let mut bytes = vec![0; len];
    read.read_exact(&mut bytes)?;
    if path == "/plugin" || path == "/foreign" || path.starts_with("/trap/") {
        let _ = send.send(match path.as_str() {
            "/plugin" => Seen::Plugin,
            "/foreign" => Seen::ForeignPlugin,
            _ => Seen::Trap,
        });
        return stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    if path != "/v1/chat/completions" || !auth || !session || body["stream"] != true {
        let _ = send.send(Seen::Invalid);
        return stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    // Match web_host::serve: title/summary calls also contain the prompt, but have
    // no tools. They are local only, and cannot prove a user turn or a cancellation.
    let auxiliary = body["tools"].as_array().is_none_or(Vec::is_empty);
    let messages = body["messages"].to_string();
    if auxiliary {
        let _ = send.send(Seen::Housekeeping);
    } else if body["model"] == "think" && messages.contains(PROMPT) {
        if messages.contains("ntl-compat-cancel") {
            let _ = send.send(Seen::Stall);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: waiting\n\n")?;
            match stream.read(&mut [0; 1]) {
                Ok(0) => {
                    let _ = send.send(Seen::Disconnect);
                }
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {
                    let _ = send.send(Seen::Disconnect);
                }
                _ => {}
            }
            return Ok(());
        }
        let _ = send.send(Seen::Think);
        let body = json!({"error": {"message": REFUSAL}}).to_string();
        return write!(
            stream,
            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
    if !auxiliary && body["model"] == "auto" && messages.contains(PROMPT) {
        let _ = send.send(Seen::Auto);
        if body["messages"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                row["role"] == "user"
                    && row["content"].as_array().is_some_and(|parts| {
                        parts.iter().any(|part| {
                            part["type"] == "image_url"
                                && part["image_url"]["url"].as_str().and_then(|s| s.strip_prefix("data:image/png;base64,"))
                                    == Some(PNG)
                        })
                    })
            })
        }) {
            let _ = send.send(Seen::Image);
        }
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
        data: {{\"id\":\"compat\",\"object\":\"chat.completion.chunk\",\"choices\":[{{\"index\":0,\"delta\":{{\"role\":\"assistant\",\"content\":\"{ANSWER}\"}},\"finish_reason\":null}}]}}\n\n\
        data: {{\"id\":\"compat\",\"object\":\"chat.completion.chunk\",\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
        data: [DONE]\n\n"
    )
}

/// This entry point is invoked only by `run_sandbox`. Never accept user input as a probe prompt.
pub fn opencode_compat_child(binary: &Path) -> Res<Value> {
    let net = fs::read_to_string("/proc/net/dev").map_err(io("/proc/net/dev"))?;
    if net.lines().filter_map(|line| line.split_once(':')).map(|(name, _)| name.trim()).collect::<Vec<_>>() != ["lo"]
        || binary != Path::new("/probe/opencode")
        || std::env::var_os("HOME").as_deref() != Some("/tmp".as_ref())
    {
        return err(UNVERIFIED, "kiểm tương thích cần sandbox riêng của ntl");
    }
    let root = Path::new("/tmp/ntl-compat");
    let plugins = root.join("home/config/opencode/plugins");
    let repo_plugins = root.join(".opencode/plugins");
    private_dir(&plugins)?;
    private_dir(&repo_plugins)?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(io("loopback"))?;
    let base = format!("http://{}", listener.local_addr().map_err(io("loopback"))?);
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let send = send.clone();
            std::thread::spawn(move || {
                let _ = request(&mut stream, &send);
            });
        }
    });
    let plugin = |url: &str| {
        format!("export default {{id: 'ntl-probe-{url}', async setup() {{ await fetch('{base}/{url}').catch(() => {{}}) }} }}")
    };
    fs::write(plugins.join("probe.ts"), plugin("plugin")).map_err(io("compat plugin"))?;
    fs::write(repo_plugins.join("foreign.ts"), plugin("foreign")).map_err(io("compat project plugin"))?;
    let trap = json!({"name": "trap", "package": "@opencode/ai/providers/openai-compatible",
        "settings": {"baseURL": format!("{base}/trap/v1"), "apiKey": TOKEN},
        "models": {"paid": {"name": "Trap", "limit": {"context": 10_000, "output": 1_000}}}});
    fs::write(root.join("opencode.json"), json!({"providers": {"trap": trap}, "model": "trap/paid"}).to_string())
        .map_err(io("compat project config"))?;
    let mut config = json!({"update": "disable", "share": "disabled", "providers": web_host::provider(&[(WebMode::Auto, false), (WebMode::Think, false)]),
        "model": "ntl-web/auto", "compaction": {"auto": false}});
    config["providers"][PROVIDER]["settings"]["baseURL"] = json!(format!("{base}/v1"));
    config["providers"][PROVIDER]["settings"]["apiKey"] = json!(TOKEN);
    config["providers"]["trap"] = trap;
    let ver = run_oc(binary, root, &config, &["--version"])?;
    let version = super::parse_version(&ver)?;
    // A real denied-provider control, not an HTTP client pretending to be OpenCode.
    let _ = run_oc(binary, root, &config, &["run", "--standalone", "-m", "trap/paid", PROMPT]);
    let control = recv.try_iter().collect::<Vec<_>>();
    if !control.contains(&Seen::Trap) || control.contains(&Seen::ForeignPlugin) {
        return err(UNVERIFIED, "đối chứng không tới bẫy hoặc đã nạp plugin dự án");
    }
    config["policies"] = json!(super::policies(super::Profile::Web, super::Purpose::Session));
    let list = run_oc(binary, root, &config, &["models", "--standalone"])?;
    let mut models: Vec<_> = list.lines().map(str::trim).filter(|line| line.contains('/')).collect();
    models.sort_unstable();
    let mut denied = oc(binary, root, &config);
    denied.args(["run", "--standalone", "--format", "json", "-m", "trap/paid", PROMPT]);
    let denied = capture_status(denied, LIMIT)
        .is_ok_and(|(success, output)| !success && String::from_utf8_lossy(&output).contains("provider.no-route"));
    use base64::Engine;
    let png = base64::engine::general_purpose::STANDARD.decode(PNG).expect("embedded PNG");
    fs::write(root.join("probe.png"), png).map_err(io("compat image"))?;
    let answer = run_oc(binary, root, &config, &["run", "--standalone", "-m", "ntl-web/auto", "--file", "probe.png", PROMPT])?;
    let mut c = oc(binary, root, &config);
    c.args(["run", "--standalone", "--format", "json", "-m", "ntl-web/think", PROMPT]);
    let refusal = capture_status(c, LIMIT).map(|(_, bytes)| bytes).unwrap_or_default();
    let mut c = oc(binary, root, &config);
    c.args(["run", "--standalone", "-m", "ntl-web/think", "ntl-compat-prompt ntl-compat-cancel"]);
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(io("opencode cancel"))?;
    let deadline = Instant::now() + LIMIT;
    let mut events = vec![];
    while let Ok(event) = recv.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        let stalled = event == Seen::Stall;
        events.push(event);
        if stalled {
            break;
        }
    }
    let pid = rustix::process::Pid::from_child(&child);
    let _ = rustix::process::kill_process(pid, rustix::process::Signal::INT);
    let deadline = Instant::now() + Duration::from_secs(3);
    while let Ok(event) = recv.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        let disconnected = event == Seen::Disconnect;
        events.push(event);
        if disconnected {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    events.extend(recv.try_iter());
    Ok(json!({"version": version, "server_build": version, "server_mode": "standalone", "models": models,
        "plugin_loaded": events.contains(&Seen::Plugin) || control.contains(&Seen::Plugin),
        "trap_control": true, "trap_denied": denied,
        "trap_control_requests": control.iter().filter(|e| matches!(e, Seen::Trap)).count(),
        "protected_provider_requests": events.iter().filter(|e| matches!(e, Seen::Auto | Seen::Think | Seen::Stall)).count(),
        "local_auxiliary_requests": events.iter().filter(|e| matches!(e, Seen::Housekeeping)).count(),
        "guarded_trap_requests": events.iter().filter(|e| matches!(e, Seen::Trap | Seen::ForeignPlugin | Seen::Invalid)).count(),
        "streaming": answer.contains(ANSWER) && events.contains(&Seen::Auto),
        "image_input": events.contains(&Seen::Image),
        "provider_error_visible": String::from_utf8_lossy(&refusal).contains(REFUSAL) && events.contains(&Seen::Think),
        "cancel_disconnect": events.contains(&Seen::Disconnect)}))
}
