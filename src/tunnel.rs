//! Runs OpenAI's tunnel-client in front of `ntl mcp serve --web`, so ChatGPT can reach this machine.
//!
//! The runtime key is typed once into a hidden prompt and kept in one private file, or, when the user asks, in the
//! desktop's Secret Service. Only tunnel-client is told where it is; ntl never puts it on a command line, in an
//! environment or in a log. ntl creates nothing on the Platform.
use crate::capability::find_program;
use crate::config::Paths;
use crate::guard::{KEEP_ENV, KEEP_NETWORK_ENV};
use crate::util::{Res, atomic_write, err, io, now, private_dir, sha256, started};
use rustix::process::{Pid, Signal, getuid, kill_process};
use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const START_LIMIT: Duration = Duration::from_secs(40);
/// The network needs up to twenty seconds to come back, and a connection that survived is heard soon after that.
const WAKE_LIMIT: Duration = Duration::from_secs(25);
/// OpenAI answers every poll within 35 s. After the machine slept, tunnel-client keeps polling on a connection that is
/// gone, and never opens another.
const STALLED_S: u64 = 100;
/// tunnel-client binaries whose release checksum was checked by hand.
const KNOWN: &[(&str, &str)] = &[("0.0.23", "6e70d8b256390aa4b7382a5a621eb48450e96606700c43e1afa438539c8dd906")];

#[derive(Serialize, Deserialize)]
struct Config {
    tunnel_id: String,
    client: PathBuf,
    client_sha256: String,
    /// Only for a control plane on this machine, as in the tests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    control_plane: Option<String>,
    #[serde(default, skip_serializing_if = "KeyStore::is_file")]
    key_store: KeyStore,
}

/// Where the runtime key rests between starts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum KeyStore {
    /// Tệp 0600 trong thư mục cấu hình
    #[default]
    File,
    /// Secret Service của desktop, qua secret-tool
    Keyring,
}

impl KeyStore {
    fn is_file(&self) -> bool {
        *self == Self::File
    }

    fn limits(self) -> &'static str {
        match self {
            Self::File => {
                "khóa nằm không mã hóa trong tệp 0600: mọi chương trình chạy bằng user của bạn đọc được, và bản sao lưu \
                 thư mục cấu hình mang theo nó"
            }
            Self::Keyring => {
                "khóa được mã hóa khi keyring khóa, nhưng khi keyring mở mọi chương trình của user bạn vẫn hỏi được, và lúc \
                 start nó nằm chốc lát trong tệp 0600 dưới XDG_RUNTIME_DIR"
            }
        }
    }
}

fn config_path(paths: &Paths) -> PathBuf {
    paths.config.join("tunnel.json")
}

fn key_path(paths: &Paths) -> PathBuf {
    paths.config.join("tunnel.key")
}

fn run_dir(paths: &Paths) -> PathBuf {
    paths.state.join("tunnel")
}

fn saved(paths: &Paths) -> Option<Config> {
    fs::read(config_path(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn load(paths: &Paths) -> Res<Config> {
    // The keyring is not asked here: that may pop up an unlock window, and `status` must never do so.
    match saved(paths) {
        Some(config) if config.key_store == KeyStore::Keyring || key_path(paths).exists() => Ok(config),
        _ => err("STATE", "chưa có tunnel. Đọc docs/tunnel.vi.md rồi chạy: ntl tunnel setup <tunnel_id>"),
    }
}

/// The key file is only trusted while it is what ntl wrote: a plain file of this user that nobody else can read.
fn check_key_file(path: &Path) -> Res<()> {
    let meta = fs::symlink_metadata(path).map_err(io(path.display()))?;
    let wrong = if !meta.file_type().is_file() {
        "không phải tệp thường (có thể là symlink)"
    } else if meta.uid() != getuid().as_raw() {
        "không thuộc về bạn"
    } else if meta.mode() & 0o7777 != 0o600 {
        "có quyền khác 0600"
    } else {
        return Ok(());
    };
    err(
        "POLICY",
        format!(
            "{} {wrong}, ntl không dùng khóa này. Nếu chính bạn đổi thì chạy chmod 600; nếu không, thu hồi khóa trên \
             Platform rồi chạy lại ntl tunnel setup",
            path.display()
        ),
    )
}

const SECRET_TOOL: &str = "/usr/bin/secret-tool";
/// Long enough for the user to type the password of a locked keyring.
const SECRET_LIMIT: Duration = Duration::from_secs(90);

/// Runs secret-tool. The secret only ever travels through its stdin and stdout.
fn secret_tool(args: &[&str], input: Option<&str>) -> Res<std::process::Output> {
    // Tests stand in a script for the real keyring. Release builds have no such switch.
    let tool = std::env::var_os("NTL_SECRET_TOOL").filter(|_| cfg!(debug_assertions)).unwrap_or_else(|| SECRET_TOOL.into());
    let fail = || io("secret-tool");
    let mut child = Command::new(&tool)
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .or_else(|_| err("BLOCKED", format!("không chạy được {SECRET_TOOL}. Cài gói libsecret-tools, hoặc dùng --store file")))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(text.as_bytes()).map_err(fail())?;
    }
    let end = Instant::now() + SECRET_LIMIT;
    while child.try_wait().map_err(fail())?.is_none() {
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            return err("BLOCKED", "keyring không trả lời. Mở khóa keyring trên desktop rồi chạy lại");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().map_err(fail())
}

fn keyring_store(paths: &Paths, tunnel_id: &str, key: &str) -> Res<()> {
    let label = format!("--label=ntl tunnel key ({})", paths.profile);
    let out = secret_tool(&["store", &label, "service", "ntl", "profile", &paths.profile, "tunnel", tunnel_id], Some(key))?;
    if !out.status.success() || keyring_lookup(paths, tunnel_id)? != key {
        return err("BLOCKED", "keyring không lưu được khóa. Mở khóa keyring rồi chạy lại, hoặc dùng --store file");
    }
    Ok(())
}

fn keyring_lookup(paths: &Paths, tunnel_id: &str) -> Res<String> {
    let out = secret_tool(&["lookup", "service", "ntl", "profile", &paths.profile, "tunnel", tunnel_id], None)?;
    let key = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || key.is_empty() {
        return err("BLOCKED", "không lấy được khóa từ keyring. Mở khóa keyring, hoặc chạy lại: ntl tunnel setup");
    }
    Ok(key)
}

/// Every key of this profile, or only the one kept for one tunnel.
fn keyring_clear(paths: &Paths, tunnel_id: Option<&str>) -> Res<()> {
    let mut args = vec!["clear", "service", "ntl", "profile", &paths.profile];
    if let Some(id) = tunnel_id {
        args.extend(["tunnel", id]);
    }
    let out = secret_tool(&args, None)?;
    // Finding nothing to clear is a silent failure; anything it says is a real one.
    if !out.status.success() && !out.stderr.is_empty() {
        return err("BLOCKED", "keyring không xóa được khóa. Mở khóa keyring rồi chạy lại");
    }
    Ok(())
}

/// Where the key of a keyring profile lies while its client starts: tmpfs, private, one per set of state directories.
fn runtime_key_path(paths: &Paths) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute())?;
    let own = sha256(run_dir(paths).as_os_str().as_encoded_bytes());
    Some(base.join(format!("ntl-key-{}", &own[..16])).join("tunnel.key"))
}

/// Gone again when `start` is over, whichever way it ended. tunnel-client resolves `file:` once, as it starts.
struct RuntimeKey(PathBuf);

impl Drop for RuntimeKey {
    fn drop(&mut self) {
        remove_runtime_key(&self.0);
    }
}

fn remove_runtime_key(path: &Path) {
    let _ = fs::remove_file(path);
    if let Some(dir) = path.parent() {
        let _ = fs::remove_dir(dir);
    }
}

fn runtime_key(paths: &Paths, tunnel_id: &str) -> Res<RuntimeKey> {
    let Some(path) = runtime_key_path(paths) else {
        return err("BLOCKED", "phiên này không có XDG_RUNTIME_DIR để đặt khóa tạm. Đăng nhập desktop, hoặc dùng --store file");
    };
    let dir = path.parent().expect("made with a parent");
    let owner = |m: fs::Metadata| m.is_dir() && m.uid() == getuid().as_raw();
    if fs::symlink_metadata(dir).is_ok_and(|m| !owner(m)) {
        return err("POLICY", format!("{} không phải thư mục của bạn, không đặt khóa ở đó", dir.display()));
    }
    let key = keyring_lookup(paths, tunnel_id)?;
    private_dir(dir)?;
    let file = RuntimeKey(path);
    atomic_write(&file.0, key.as_bytes(), 0o600)?;
    Ok(file)
}

pub fn configured(paths: &Paths) -> bool {
    load(paths).is_ok()
}

/// One line from the user's own terminal, not shown. Refuses anything that is not a terminal, so a key is never piped
/// from a command that would leave it in a history.
fn hidden_line(question: &str) -> Res<String> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .or_else(|_| err("BLOCKED", "cần một terminal thật để nhập khóa. Tự chạy lệnh này trong terminal của bạn"))?;
    let shown = tcgetattr(&tty).map_err(|e| io("/dev/tty")(e.into()))?;
    let mut hidden = shown.clone();
    hidden.local_modes -= LocalModes::ECHO;
    write!(tty, "{question}").map_err(io("/dev/tty"))?;
    tcsetattr(&tty, OptionalActions::Flush, &hidden).map_err(|e| io("/dev/tty")(e.into()))?;
    let mut line = String::new();
    let read = tty.try_clone().and_then(|t| BufReader::new(t.take(4096)).read_line(&mut line));
    let _ = tcsetattr(&tty, OptionalActions::Now, &shown);
    let _ = writeln!(tty);
    read.map_err(io("/dev/tty"))?;
    Ok(line.trim().to_string())
}

pub fn setup(
    paths: &Paths,
    tunnel_id: &str,
    client: Option<&Path>,
    control_plane: Option<String>,
    store: Option<KeyStore>,
) -> Res<Value> {
    let valid = tunnel_id.strip_prefix("tunnel_").is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    if !valid {
        return err("SCHEMA", "tunnel_id có dạng tunnel_ và 32 ký tự hex. Đây không phải chỗ dán khóa");
    }
    if control_plane.as_ref().is_some_and(|u| !u.starts_with("http://127.0.0.1:")) {
        return err("POLICY", "--control-plane chỉ dùng để thử với máy chủ trên 127.0.0.1");
    }
    let found = client.map(Path::to_path_buf).or_else(|| find_program(paths, "tunnel-client"));
    let Some(client) = found else { return err("BLOCKED", "chưa có tunnel-client. Xem docs/tunnel.vi.md, mục cài") };
    let client = fs::canonicalize(&client).map_err(io(client.display()))?;
    let hash = sha256(&fs::read(&client).map_err(io(client.display()))?);
    let known = KNOWN.iter().find(|(_, sum)| *sum == hash).map(|(version, _)| *version);
    if running(paths).is_some() {
        return err("STATE", "tunnel đang chạy. Chạy trước: ntl tunnel stop");
    }
    let moved = load(paths).is_ok_and(|old| old.tunnel_id != tunnel_id);
    let old = saved(paths);
    let before = old.as_ref().map(|c| c.key_store);
    let store = store.or(before).unwrap_or_default();
    if store == KeyStore::Keyring {
        // Fails before the user is asked for a key that could not be kept.
        secret_tool(&["--help"], None)?;
    }
    let key = hidden_line("Dán runtime key chỉ có quyền Tunnels Read + Use, rồi Enter. Khóa không hiện ra: ")?;
    if key.len() < 20 || !key.starts_with("sk-") || key.contains(char::is_whitespace) {
        return err("SCHEMA", "đây không giống một API key. Chưa lưu gì");
    }
    // A second paste goes on the same hidden line, where the user cannot see it.
    if ["sk-proj-", "sk-svcacct-", "sk-admin-"].iter().any(|start| key[3..].contains(start)) {
        return err("SCHEMA", "có hai khóa dính liền nhau. Chạy lại và dán đúng một lần. Chưa lưu gì");
    }
    if key.starts_with("sk-admin") {
        return err("POLICY", "đây là admin key, quá rộng. Tạo runtime key giới hạn Tunnels Read + Use. Chưa lưu gì");
    }
    match store {
        KeyStore::File => atomic_write(&key_path(paths), key.as_bytes(), 0o600)?,
        KeyStore::Keyring => keyring_store(paths, tunnel_id, &key)?,
    }
    let config = Config { tunnel_id: tunnel_id.into(), client, client_sha256: hash, control_plane, key_store: store };
    atomic_write(&config_path(paths), &serde_json::to_vec_pretty(&config).expect("serializable"), 0o600)?;
    // One copy of the key: the other store, and an entry for another tunnel, give theirs up.
    if store == KeyStore::Keyring {
        remove_file(&key_path(paths))?;
    }
    if let Some(old) = old.filter(|c| c.key_store == KeyStore::Keyring) {
        if store == KeyStore::File {
            keyring_clear(paths, None)?;
        } else if old.tunnel_id != tunnel_id {
            keyring_clear(paths, Some(&old.tunnel_id))?;
        }
    }
    if moved {
        // Another tunnel may lead to another workspace. Cards and proofs made through the old one end here.
        crate::evidence::account_changed(paths)?;
    }
    Ok(json!({"saved": true, "client": config.client, "client_version": known, "key_store": store,
        "client_checksum": if known.is_some() { "khớp bản phát hành chính thức" } else { "UNKNOWN: không có trong danh sách đã kiểm tra" },
        "next": "ntl tunnel start"}))
}

/// The process recorded by `start`, if it still is that process.
fn running(paths: &Paths) -> Option<Pid> {
    let pid: i32 = fs::read_to_string(run_dir(paths).join("pid")).ok()?.trim().parse().ok()?;
    let args = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let socket = run_dir(paths).join("health.sock");
    let ours = args.split(|b| *b == 0).any(|a| a == socket.to_string_lossy().as_bytes());
    let owner = fs::metadata(format!("/proc/{pid}")).ok()?.uid();
    (ours && owner == getuid().as_raw()).then(|| Pid::from_raw(pid)).flatten()
}

/// When the running client started, in seconds.
pub fn since(paths: &Paths) -> Option<u64> {
    started(running(paths)?)
}

/// The body of a page of the client's own health server, if it answers 200.
fn ask(paths: &Paths, path: &str) -> Option<String> {
    let mut stream = UnixStream::connect(run_dir(paths).join("health.sock")).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    write!(stream, "GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n").ok()?;
    let mut answer = String::new();
    stream.take(1024 * 1024).read_to_string(&mut answer).ok()?;
    let (head, body) = answer.split_once("\r\n\r\n")?;
    (head.split(' ').nth(1) == Some("200")).then(|| body.to_string())
}

fn healthy(paths: &Paths, path: &str) -> bool {
    ask(paths, path).is_some()
}

/// When OpenAI last answered this client's question for work. A poll may stay open for a while before its answer.
fn polled_at(paths: &Paths) -> Option<u64> {
    let metrics = ask(paths, "/metrics")?;
    let line = metrics.lines().find(|l| l.starts_with("commands_poll_last_successful_timestamp_seconds"))?;
    let at: f64 = line.rsplit(' ').next()?.parse().ok()?;
    (at > 0.0).then_some(at as u64)
}

/// HTTP statuses OpenAI has given this client. `/readyz` says ready even while every one of them is a refusal.
fn answers(paths: &Paths) -> Vec<u16> {
    let metrics = ask(paths, "/metrics").unwrap_or_default();
    let ours = |l: &&str| l.starts_with("http_client_request_duration_seconds_count") && l.contains("/v1/tunnel");
    let status = |l: &str| l.split_once("http_response_status_code=\"")?.1.split('"').next()?.parse().ok();
    metrics.lines().filter(ours).filter_map(status).collect()
}

/// The last sign of life: an answer from OpenAI, or the start.
fn heard_at(paths: &Paths) -> Option<u64> {
    let started = fs::metadata(run_dir(paths).join("pid")).ok().and_then(|m| u64::try_from(m.mtime()).ok());
    polled_at(paths).max(started).filter(|_| running(paths).is_some())
}

/// Runs, and has not heard from OpenAI for longer than a poll can take.
fn stalled(paths: &Paths) -> bool {
    heard_at(paths).is_some_and(|at| now() > at + STALLED_S)
}

/// Left by `stop`, so that nobody but the user turns the tunnel on again.
fn stopped_path(paths: &Paths) -> PathBuf {
    run_dir(paths).join("stopped")
}

/// Brings back a tunnel that died or went deaf while OpenCode is open. Returns whether it had to.
pub fn revive(paths: &Paths) -> Res<bool> {
    if !configured(paths) || stopped_path(paths).exists() || (running(paths).is_some() && !stalled(paths)) {
        return Ok(false);
    }
    start(paths, false).map(|_| true)
}

/// The machine slept. A client from before may poll on a dead connection for minutes, so it has to prove otherwise now.
/// Leaves a note of how long it took until OpenAI answered again.
pub fn woke(paths: &Paths) -> Res<()> {
    let at = now();
    if !configured(paths) || stopped_path(paths).exists() {
        return Ok(());
    }
    let heard = || polled_at(paths).is_some_and(|heard| heard >= at);
    let end = Instant::now() + WAKE_LIMIT;
    while running(paths).is_some() && !heard() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(500));
    }
    let restarted = !heard();
    if restarted {
        launch(paths, false, at)?;
    }
    let note = json!({"woke_at": at, "ready_at": now(), "restarted": restarted});
    atomic_write(&run_dir(paths).join("wake.json"), &serde_json::to_vec(&note).expect("serializable"), 0o600)
}

/// Runs and still hears OpenAI.
pub fn up(paths: &Paths) -> bool {
    running(paths).is_some() && !stalled(paths)
}

fn refusal(status: Option<u16>) -> (&'static str, &'static str) {
    match status {
        Some(401) => ("BLOCKED", "khóa sai hoặc đã bị xóa (401). Tạo khóa mới rồi chạy lại ntl tunnel setup"),
        Some(403) => ("BLOCKED_PERMISSION", "khóa thiếu quyền Tunnels Read + Use, hoặc thuộc tổ chức khác (403)"),
        Some(404) => ("BLOCKED", "không thấy tunnel này trong tổ chức của khóa (404)"),
        _ => ("BLOCKED", "mất mạng, hoặc khóa hay tunnel bị từ chối"),
    }
}

/// This binary: where it is, and which build. An update in place changes the second half.
fn serving() -> Res<String> {
    let exe = std::env::current_exe().and_then(fs::canonicalize).map_err(io("current_exe"))?;
    let meta = fs::metadata(&exe).map_err(io(exe.display()))?;
    Ok(format!("{}\n{}.{:09} {}", exe.display(), meta.mtime(), meta.mtime_nsec(), meta.len()))
}

/// The tunnel that runs leads to another build of ntl, whose rules for cards and requests may differ from this one's.
pub fn other_build(paths: &Paths) -> bool {
    let started_with = fs::read_to_string(run_dir(paths).join("serves"));
    running(paths).is_some() && started_with.is_ok_and(|s| serving().is_ok_and(|mine| mine != s))
}

/// Starts the tunnel unless it runs already, and waits until OpenAI has accepted the key.
pub fn start(paths: &Paths, mock: bool) -> Res<Value> {
    launch(paths, mock, 0)
}

/// `since`: a client that is older and has heard nothing from then on is replaced.
fn launch(paths: &Paths, mock: bool, since: u64) -> Res<Value> {
    let config = load(paths)?;
    let dir = run_dir(paths);
    private_dir(&dir)?;
    let lock =
        OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(dir.join("lock")).map_err(io("lock"))?;
    lock.lock().map_err(io("lock"))?;
    let _ = fs::remove_file(stopped_path(paths));
    // Another version left running may not know what this one writes. Not while it carries somebody's request.
    let serves = serving()?;
    let same = fs::read_to_string(dir.join("serves")).is_ok_and(|s| s == serves);
    // Another session may have replaced it while this one waited for the lock.
    if stalled(paths) || heard_at(paths).is_some_and(|at| at < since) || (!same && !crate::relay::any_busy(paths)) {
        end(paths)?;
    }
    if running(paths).is_some() {
        return Ok(status(paths));
    }
    if sha256(&fs::read(&config.client).map_err(io(config.client.display()))?) != config.client_sha256 {
        return err("POLICY", "tunnel-client đã đổi từ lúc cài đặt. Kiểm tra checksum rồi chạy lại: ntl tunnel setup");
    }
    let exe = std::env::current_exe().and_then(fs::canonicalize).map_err(io("current_exe"))?;
    let Some(exe) = exe.to_str().filter(|s| !s.contains(['"', '\\', '\n'])) else {
        return err("PATH", "đường dẫn của ntl có ký tự không hỗ trợ");
    };
    let temporary = match config.key_store {
        KeyStore::File => {
            check_key_file(&key_path(paths))?;
            None
        }
        KeyStore::Keyring => Some(runtime_key(paths, &config.tunnel_id)?),
    };
    let key_file = temporary.as_ref().map_or_else(|| key_path(paths), |t| t.0.clone());
    let log = OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(dir.join("client.log"));
    let log: File = log.map_err(io("client.log"))?;
    let _ = fs::remove_file(dir.join("health.sock"));
    let mut c = Command::new(&config.client);
    c.env_clear().envs(std::env::vars_os().filter(|(k, _)| {
        k.to_str().is_some_and(|k| KEEP_ENV.contains(&k) || KEEP_NETWORK_ENV.contains(&k) || k.starts_with("LC_"))
    }));
    c.envs(paths.inherited());
    c.args(["run", "--control-plane.tunnel-id", &config.tunnel_id])
        .arg("--control-plane.api-key")
        .arg(format!("file:{}", key_file.display()))
        .arg("--mcp.command")
        .arg(format!("\"{exe}\" mcp serve --web{}", if mock { " --mock" } else { "" }))
        .arg("--health.unix-socket")
        .arg(dir.join("health.sock"))
        .args(["--log.format", "struct-text", "--log.level", "warn"]);
    if let Some(url) = &config.control_plane {
        c.args(["--control-plane.base-url", url]);
    }
    c.current_dir(&dir).stdin(Stdio::null()).stdout(log.try_clone().map_err(io("client.log"))?).stderr(log).process_group(0);
    let mut child = c.spawn().map_err(io(config.client.display()))?;
    atomic_write(&dir.join("pid"), child.id().to_string().as_bytes(), 0o600)?;
    atomic_write(&dir.join("serves"), serves.as_bytes(), 0o600)?;
    let end = Instant::now() + START_LIMIT;
    loop {
        let answers = answers(paths);
        if answers.iter().any(|s| (200..300).contains(s)) && healthy(paths, "/readyz") {
            return Ok(status(paths));
        }
        let refused = answers.iter().copied().find(|s| matches!(s, 401 | 403 | 404));
        let ended = matches!(child.try_wait(), Ok(Some(_)) | Err(_));
        if ended || refused.is_some() || Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(dir.join("pid"));
            let (code, why) = refusal(refused);
            return err(code, format!("tunnel-client không sẵn sàng: {why}. Xem {}", dir.join("client.log").display()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// ChatGPT cannot reach this machine after this.
pub fn stop(paths: &Paths) -> Res<Value> {
    private_dir(&run_dir(paths))?;
    atomic_write(&stopped_path(paths), b"", 0o600)?;
    // Left behind only by a `start` that was killed.
    if let Some(path) = runtime_key_path(paths) {
        remove_runtime_key(&path);
    }
    Ok(json!({"running": false, "stopped": end(paths)?}))
}

fn end(paths: &Paths) -> Res<bool> {
    let Some(pid) = running(paths) else { return Ok(false) };
    let kill = |signal| kill_process(pid, signal).map_err(|e| io("dừng tunnel")(e.into()));
    kill(Signal::TERM)?;
    let end = Instant::now() + Duration::from_secs(8);
    while running(paths).is_some() {
        if Instant::now() >= end {
            kill(Signal::KILL)?;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    for file in ["pid", "serves"] {
        let _ = fs::remove_file(run_dir(paths).join(file));
    }
    Ok(true)
}

pub fn status(paths: &Paths) -> Value {
    let (pid, stalled) = (running(paths), stalled(paths));
    let store = saved(paths).map(|c| c.key_store);
    json!({
        "key_store": store, "key_limits": store.map(KeyStore::limits),
        "configured": configured(paths), "running": pid.is_some(), "pid": pid.map(Pid::as_raw_nonzero),
        "live": pid.is_some() && healthy(paths, "/healthz"), "ready": pid.is_some() && !stalled && healthy(paths, "/readyz"),
        "other_build": other_build(paths), "stalled": stalled, "polled_at": pid.and_then(|_| polled_at(paths)), "openai_answers": pid.map(|_| answers(paths)), "log": run_dir(paths).join("client.log"),
        "note": "ready chỉ nói tunnel-client hoạt động. Bằng chứng ChatGPT gọi tới là lượt thật, xem ntl modes",
    })
}

fn remove_file(path: &Path) -> Res<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(path.display())(e)),
        _ => Ok(()),
    }
}

/// Stops the tunnel and deletes the key here. The key and the tunnel on the Platform are the user's to delete.
pub fn forget(paths: &Paths) -> Res<Value> {
    stop(paths)?;
    // Asked only when the key was put there, so a machine without a keyring can still forget a file.
    if saved(paths).is_some_and(|c| c.key_store == KeyStore::Keyring) {
        keyring_clear(paths, None)?;
    }
    for path in [key_path(paths), config_path(paths)] {
        remove_file(&path)?;
    }
    Ok(
        json!({"removed": true, "next": "xóa runtime key và tunnel ở https://platform.openai.com/settings/organization, và plugin ntl ở https://chatgpt.com/plugins"}),
    )
}
