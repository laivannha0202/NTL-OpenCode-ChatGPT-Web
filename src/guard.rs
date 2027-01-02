//! `ntl open`: starts OpenCode so that no model provider can be reached, or refuses to start it.
//!
//! Strict mode has two independent layers. OpenCode gets a private profile whose policies deny every provider, and
//! its whole process tree runs in a network namespace with nothing but loopback. The second layer does not depend on
//! how OpenCode reads its settings. `--web` keeps both: the one provider it allows is `web_host` on that loopback, and
//! ChatGPT is reached by the user's browser and the tunnel, outside. `--chatgpt` needs the network, so it only has the
//! first layer and says so.
//!
//! Every question asked before the start is asked without a network, whichever mode follows. Managing sign-ins
//! (`ntl auth`) is a separate path with fixed arguments: it can always inspect and repair a profile the guard refuses,
//! and it can never start a session.
use crate::auth::{self, Connection, Kind, Login, OPENAI, UNVERIFIED};
use crate::browser::{self, CustomMcp};
use crate::capability::find_program;
use crate::config::{Paths, Project, WebMode};
use crate::context;
use crate::evidence;
use crate::install;
use crate::relay;
use crate::resume::Recovery;
use crate::tunnel;
use crate::util::{Res, atomic_write, err, io, now, now_ms, private_dir, random_hex};
use crate::web_host;
use clap::ValueEnum;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod opencode_compat;
use opencode_compat::Checked;
pub use opencode_compat::{opencode_check, opencode_compat_child, opencode_status};

/// Everything else in the user's environment is dropped: provider keys, OPENCODE_* overrides, proxies.
pub const KEEP_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TERM",
    "COLORTERM",
    "TERM_PROGRAM",
    "TMUX",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "DBUS_SESSION_BUS_ADDRESS",
    "TMPDIR",
    "EDITOR",
    "VISUAL",
];
/// Only for `--chatgpt` and the browser window, which have to reach OpenAI.
pub const KEEP_NETWORK_ENV: &[&str] =
    &["HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS"];

const MAX_ANSWER: u64 = 1024 * 1024;
/// How often an open `--web` session looks whether its tunnel still hears OpenAI.
const TUNNEL_CHECK: Duration = Duration::from_secs(15);
const CARD_CHECK: Duration = Duration::from_secs(1);
/// The clock on the wall ran this much further than the process did: the machine slept, and no connection survived.
const SLEPT_S: u64 = 10;
const KEPT_ATTEMPTS: usize = 20;
/// The sign-in OpenAI documents for other programs. The two older Codex methods talk to an unpublished endpoint.
const SIGN_IN_METHOD: &str = "chatgpt-token-sharing";

/// Strict and ChatGPT sign-in never share a credential store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Profile {
    Free,
    Chatgpt,
    Web,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Chatgpt => "chatgpt",
            Self::Web => "web",
        }
    }
}

/// `ntl go`: the mode that is selected when OpenCode opens, and the paired link to go on with, if any. The other mode
/// stays in `/models` whenever it is allowed there.
#[derive(Clone)]
pub struct Go {
    pub mode: WebMode,
    /// The session of that link. It may have been left in the other mode.
    pub session: Option<String>,
}

/// How the user asked to open OpenCode.
#[derive(Clone)]
pub enum Access {
    /// No provider at all.
    Strict,
    /// `credits_off` is the user's word that ChatGPT may not spend credits for other apps.
    Plan { credits_off: bool },
    /// `trial` adds one mode that has not been verified yet.
    Web { trial: Option<WebMode>, browser: bool, go: Option<Go> },
}

/// What one OpenCode process is allowed to be for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// The session the user asked for.
    Session,
    /// Connect or disconnect OpenAI. No provider is usable, so nothing can be inferred.
    SignIn,
    /// List or remove stored sign-ins, always without a network. Policies are absent on purpose: OpenCode leaves
    /// out of `auth list` every integration that `integration.connect` denies, so a locked profile looks empty.
    Inspect,
}

fn preflight_limit() -> Duration {
    let test = std::env::var("NTL_PREFLIGHT_MS").ok().filter(|_| cfg!(debug_assertions)).and_then(|v| v.parse().ok());
    test.map_or(Duration::from_secs(45), Duration::from_millis)
}

/// Output of a short command. Killing bubblewrap takes everything below it along.
fn capture(command: Command) -> Result<Vec<u8>, &'static str> {
    capture_for(command, preflight_limit())
}

fn capture_for(command: Command, limit: Duration) -> Result<Vec<u8>, &'static str> {
    let (success, bytes) = capture_status(command, limit)?;
    if success { Ok(bytes) } else { Err("báo lỗi") }
}

fn capture_status(mut command: Command, limit: Duration) -> Result<(bool, Vec<u8>), &'static str> {
    let end = Instant::now() + limit;
    let spawned = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = spawned.map_err(|_| "không chạy được")?;
    let stdout = child.stdout.take().expect("piped");
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = vec![];
        let read = stdout.take(MAX_ANSWER + 1).read_to_end(&mut bytes);
        let _ = send.send(read.map(|_| bytes));
    });
    let answer = match receive.recv_timeout(end.saturating_duration_since(Instant::now())) {
        Ok(Ok(bytes)) if bytes.len() as u64 <= MAX_ANSWER => Ok(bytes),
        Ok(Ok(_)) => Err("trả về quá nhiều dữ liệu"),
        Ok(Err(_)) => Err("ngắt giữa chừng"),
        Err(_) => Err("không trả lời trong thời hạn"),
    };
    while answer.is_ok() && Instant::now() < end {
        match child.try_wait() {
            Ok(Some(status)) => return answer.map(|b| (status.success(), b)),
            Err(_) => return Err("không đọc được trạng thái"),
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    answer.and(Err("không kết thúc trong thời hạn"))
}

fn parse_version(text: &str) -> Res<String> {
    let version = text.trim().strip_prefix("opencode ").unwrap_or(text.trim()).trim_start_matches('v');
    let core = version.split_once('-').map_or(version, |(core, _)| core);
    let numbers: Vec<_> = core.split('.').collect();
    if version.len() <= 32 && numbers.len() == 3 && numbers[0] == "2" && numbers.iter().all(|n| n.parse::<u32>().is_ok()) {
        return Ok(version.to_owned());
    }
    err(UNVERIFIED, "không xác định được phiên bản OpenCode, hoặc không phải 2.x")
}

fn offline_flags(c: &mut Command, config: String, network: bool) {
    c.env("OPENCODE_CONFIG_CONTENT", config)
        .env("OPENCODE_CONFIG_PROJECT_DISABLE", "1")
        .env("OPENCODE_DISABLE_CLAUDE_CODE", "1")
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
        .env("OPENCODE_DISABLE_FREE_MODELS", "1")
        .env("OPENCODE_DISABLE_MODELS_FETCH", "1");
    if !network {
        c.env("OPENCODE_DISABLE_TELEMETRY", "1");
    }
}

fn policies(profile: Profile, purpose: Purpose) -> Vec<Value> {
    let mut rules = vec![];
    if purpose != Purpose::Inspect {
        for action in
            ["provider.use", "integration.use", "integration.connect", "websearch.use", "mcp.use", "experimental.server.pair"]
        {
            rules.push(json!({"action": action, "resource": "*", "effect": "deny"}));
        }
    }
    let mut allow = |action: &str, resource: &str| {
        rules.push(json!({"action": action, "resource": resource, "effect": "allow"}));
    };
    match purpose {
        Purpose::SignIn => allow("integration.connect", OPENAI),
        Purpose::Session if profile == Profile::Chatgpt => {
            allow("provider.use", OPENAI);
            allow("integration.use", OPENAI);
            allow("integration.use", "openai#*");
        }
        Purpose::Session if profile == Profile::Web => {
            allow("provider.use", web_host::PROVIDER);
            allow("integration.use", web_host::PROVIDER);
        }
        _ => {}
    }
    rules
}

struct Guard<'a> {
    paths: &'a Paths,
    opencode: PathBuf,
    dir: &'a Path,
    profile: Profile,
    /// Modes offered with `Profile::Web`, and whether each is verified.
    web: Vec<(WebMode, bool)>,
    /// Which of them a new session begins with.
    first: Option<WebMode>,
    checked: Option<Checked>,
}

impl<'a> Guard<'a> {
    fn new(paths: &'a Paths, dir: &'a Path, profile: Profile) -> Res<Self> {
        match find_program(paths, "opencode") {
            Some(binary) => {
                let opencode = fs::canonicalize(binary).map_err(io("opencode"))?;
                if opencode.starts_with(dir) && dir != paths.state {
                    return err(UNVERIFIED, "không dùng opencode nằm trong thư mục dự án");
                }
                Ok(Self { paths, opencode, dir, profile, web: vec![], first: None, checked: None })
            }
            None => err("BLOCKED", "không tìm thấy opencode"),
        }
    }

    fn home(&self) -> PathBuf {
        profile_dir(self.paths, self.profile)
    }

    fn prepare(&self) -> Res<()> {
        for name in ["config", "data", "state", "cache"] {
            private_dir(&self.home().join(name))?;
        }
        install::write_plugin(&self.home().join("config/opencode/plugins/ntl-web"))
    }

    fn config(&self, purpose: Purpose) -> String {
        let mut config = json!({"policies": policies(self.profile, purpose), "share": "disabled", "update": "disable"});
        if self.profile == Profile::Web {
            config["providers"] = web_host::provider(&self.web);
            config["compaction"] = json!({"auto": false});
            if let Some(mode) = self.first {
                config["model"] = json!(format!("{}/{}", web_host::PROVIDER, mode.name()));
            }
        }
        config.to_string()
    }

    /// `program` in the locked environment. Bubblewrap ties its life to ours in every case.
    fn command(&self, program: &Path, purpose: Purpose, network: bool) -> Command {
        let mut c = Command::new("/usr/bin/bwrap");
        c.args(["--dev-bind", "/", "/", "--die-with-parent"]);
        if !network {
            c.arg("--unshare-net");
        }
        c.arg("--").arg(program);
        c.current_dir(self.dir).env_clear();
        let kept = std::env::vars_os().filter(|(k, _)| {
            k.to_str()
                .is_some_and(|k| KEEP_ENV.contains(&k) || k.starts_with("LC_") || (network && KEEP_NETWORK_ENV.contains(&k)))
        });
        c.envs(kept);
        for (var, name) in
            [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache")]
        {
            c.env(var, self.home().join(name));
        }
        // The plugin starts `ntl rpc` from inside this profile; it still has to find the user's own ntl state.
        c.envs(self.paths.inherited());
        offline_flags(&mut c, self.config(purpose), network);
        c
    }

    /// Ask OpenCode something, without a network and in a bounded time.
    fn ask(&self, purpose: Purpose, args: &[&str]) -> Res<Vec<u8>> {
        let mut c = self.command(&self.opencode, purpose, false);
        c.args(args);
        capture(c).or_else(|why| err(UNVERIFIED, format!("opencode {} {why}, ntl dừng trước khi mở phiên", args.join(" "))))
    }

    /// The parser in `auth` was written against 2.x. Another major version may mean something else by the same words.
    fn version(&self) -> Res<String> {
        let mut c = self.command(&self.opencode, Purpose::Inspect, false);
        c.arg("--version");
        let text = capture(c).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default();
        parse_version(&text)
    }

    fn isolated(&self) -> Res<()> {
        let mut c = self.command(Path::new("/bin/sh"), Purpose::Inspect, false);
        c.args(["-c", r#"test "$(grep -c : /proc/net/dev)" = 1"#]);
        capture(c)
            .map(|_| ())
            .or_else(|_| err(UNVERIFIED, "không tạo được không gian mạng riêng bằng bubblewrap, ntl không mở OpenCode"))
    }

    fn connections(&self) -> Res<Vec<Connection>> {
        auth::parse(&self.ask(Purpose::Inspect, &["auth", "list", "--format", "json", "--standalone"])?)
    }

    /// OpenCode reads these files beside the settings ntl passes, and one of them can point `openai` at any address.
    fn no_foreign_config(&self) -> Res<()> {
        let dir = self.home().join("config/opencode");
        let mut found: Vec<PathBuf> =
            ["opencode.json", "opencode.jsonc", "config.json"].iter().map(|f| dir.join(f)).filter(|p| p.exists()).collect();
        for folder in ["plugin", "plugins"] {
            let entries = fs::read_dir(dir.join(folder)).into_iter().flatten().flatten();
            found.extend(entries.map(|e| e.path()).filter(|p| *p != dir.join("plugins/ntl-web")));
        }
        match found.first() {
            None => Ok(()),
            Some(path) => {
                err(UNVERIFIED, format!("{} không do ntl tạo và có thể đổi nơi nhận yêu cầu. Hãy bỏ nó ra", path.display()))
            }
        }
    }

    /// Everything that has to hold before the user's own words reach OpenCode.
    fn verify(&mut self, attempt: &mut Attempt) -> Res<()> {
        self.isolated()?;
        if self.profile == Profile::Web {
            let checked = Checked::confirm(self.paths, &self.opencode, &self.home(), true)?;
            self.opencode = checked.program().to_owned();
            attempt.set("fallback", json!(checked.is_fallback()));
            self.checked = Some(checked);
        }
        let version = match &self.checked {
            Some(checked) => checked.version().clone(),
            None => json!(self.version()?),
        };
        attempt.set("opencode_version", version);
        if self.profile != Profile::Free {
            self.no_foreign_config()?;
        }
        if self.profile == Profile::Chatgpt {
            let login = auth::chatgpt_only(&self.connections()?)?;
            attempt.set("auth_kind", json!(if login == Login::None { "none" } else { "chatgpt_oauth" }));
            if login == Login::None {
                return err(UNVERIFIED, "profile ChatGPT chưa đăng nhập. Chạy: ntl auth login");
            }
        }
        let listed = String::from_utf8_lossy(&self.ask(Purpose::Session, &["models", "--standalone"])?).into_owned();
        let models: Vec<&str> = listed.lines().map(str::trim).filter(|l| l.contains('/')).collect();
        let allowed = |model: &str| match self.profile {
            Profile::Free => false,
            Profile::Chatgpt => model.starts_with("openai/"),
            Profile::Web => model.split_once('/').is_some_and(|(provider, id)| {
                provider == web_host::PROVIDER && WebMode::parse(id).is_some_and(|m| self.web.iter().any(|(w, _)| *w == m))
            }),
        };
        if let Some(model) = models.iter().find(|m| !allowed(m)) {
            return err(UNVERIFIED, format!("OpenCode vẫn cho phép {model} dù đã khóa. Kiểm tra /etc/opencode"));
        }
        if self.profile == Profile::Web && models.len() != self.web.len() {
            return err(UNVERIFIED, "OpenCode không nhận đủ model của ntl. Phiên bản này có thể đã đổi cách khai báo provider");
        }
        let mut providers: Vec<&str> = models.iter().filter_map(|m| m.split('/').next()).collect();
        providers.dedup();
        attempt.set("provider_ids", json!(providers));
        Ok(())
    }
}

fn profile_dir(paths: &Paths, profile: Profile) -> PathBuf {
    paths.state.join("opencode").join(profile.name())
}

/// One `ntl open`, in its own file, so two sessions never overwrite each other's evidence.
struct Attempt {
    file: PathBuf,
    record: Value,
}

fn attempts_dir(paths: &Paths) -> PathBuf {
    paths.state.join("cost")
}

/// Oldest first: names begin with the start time.
fn attempts(paths: &Paths) -> Vec<PathBuf> {
    let entries = fs::read_dir(attempts_dir(paths)).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries.map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files
}

impl Attempt {
    fn begin(paths: &Paths, profile: Profile) -> Res<Self> {
        private_dir(&attempts_dir(paths))?;
        let old = attempts(paths);
        for file in &old[..old.len().saturating_sub(KEPT_ATTEMPTS - 1)] {
            let _ = fs::remove_file(file);
        }
        let id = random_hex(6)?;
        let mut attempt = Self {
            file: attempts_dir(paths).join(format!("{:015}-{id}.json", now_ms())),
            record: json!({
                "attempt_id": id, "started_at": now(), "profile": profile.name(),
                "mode": match profile { Profile::Free => "strict_free", Profile::Chatgpt => "chatgpt_plan", Profile::Web => "web_free" },
                "auth_kind": if profile == Profile::Chatgpt { "UNKNOWN" } else { "not_checked" }, "provider_ids": [], "opencode_version": null,
                "reason": null, "exit_code": null,
                // ntl has no meter on OpenCode's traffic, so these two are never numbers.
                "paid_inference_requests_observed": "UNKNOWN", "requests_blocked": "UNKNOWN",
                "isolation": "none", "coverage": "chưa mở OpenCode ở lần này", "charge_evidence": "UNKNOWN",
            }),
        };
        attempt.stage("preflight")?;
        Ok(attempt)
    }

    fn set(&mut self, key: &str, value: Value) {
        self.record[key] = value;
    }

    fn stage(&mut self, stage: &str) -> Res<()> {
        self.set("stage", json!(stage));
        self.set("observed_at", json!(now()));
        atomic_write(&self.file, &serde_json::to_vec_pretty(&self.record).expect("serializable"), 0o600)
    }

    fn launched(&mut self, profile: Profile) -> Res<()> {
        let (isolation, coverage) = match profile {
            Profile::Free => (
                "loopback_only",
                "suy ra từ cách ly, không phải số đo: nhân Linux chỉ cho mọi tiến trình con của lần mở này dùng loopback. \
                 Không gồm opencode mở ngoài ntl, trình duyệt và tunnel-client",
            ),
            Profile::Web => (
                "loopback_only",
                "suy ra từ cách ly, không phải số đo: OpenCode và tiến trình con chỉ có loopback, nơi chỉ có ntl. Lượt ChatGPT đi qua \
                 trình duyệt và tunnel-client ở ngoài, theo hạn mức gói. Không gồm hai chương trình đó",
            ),
            Profile::Chatgpt => (
                "provider_policy",
                "chỉ kiểm tra provider và loại đăng nhập trước khi mở. Có mạng, không quan sát yêu cầu nào đã gửi",
            ),
        };
        self.set("isolation", json!(isolation));
        self.set("coverage", json!(coverage));
        self.stage("launched")
    }
}

/// `--server` would attach to someone else's OpenCode, with its own providers. Other subcommands manage shared services.
fn check_args(dir: &Path, args: &[String]) -> Res<()> {
    if let Some(bad) = args.iter().find(|a| *a == "--" || *a == "--server" || a.starts_with("--server=")) {
        return err(UNVERIFIED, format!("không chuyển {bad} vì có thể vô hiệu hóa --standalone hoặc nối tới OpenCode khác"));
    }
    let Some(first) = args.first().filter(|a| !a.starts_with('-')) else { return Ok(()) };
    if first == "auth" {
        return err(UNVERIFIED, "đăng nhập và đăng xuất dùng lệnh riêng: ntl auth status, ntl auth login, ntl auth logout");
    }
    if ["run", "mini", "models", "session", "stats"].contains(&first.as_str()) || dir.join(first).is_dir() {
        return Ok(());
    }
    err(UNVERIFIED, format!("ntl open không chuyển lệnh \"{first}\" cho OpenCode"))
}

/// The most recent `ntl open`, whatever became of it, and a line for each earlier one.
pub fn last_report(paths: &Paths) -> Value {
    let read = |file: &PathBuf| fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let mut all: Vec<Value> = attempts(paths).iter().rev().filter_map(read).collect();
    if all.is_empty() {
        let old = paths.state.join("cost-guard.json").exists();
        return json!({"attempt_id": null, "stage": "none", "mode": "none", "provider_ids": [], "auth_kind": "UNKNOWN",
            "paid_inference_requests_observed": "UNKNOWN", "requests_blocked": "UNKNOWN", "isolation": "none",
            "coverage": if old { "chỉ có báo cáo của bản 0.3, không dùng làm bằng chứng" } else { "chưa mở OpenCode bằng ntl open lần nào" },
            "charge_evidence": "UNKNOWN"});
    }
    let earlier: Vec<Value> = all[1..]
        .iter()
        .map(|a| json!({"attempt_id": a["attempt_id"], "started_at": a["started_at"], "profile": a["profile"], "stage": a["stage"]}))
        .collect();
    let mut last = all.swap_remove(0);
    last["earlier"] = json!(earlier);
    last
}

/// The modes to offer, after everything that has to hold before a request may leave for ChatGPT. Every confirmed one, and
/// the one on trial: which of them the user begins with takes none of the others away.
fn web_ready(
    paths: &Paths,
    dir: &Path,
    trial: Option<WebMode>,
    go: bool,
    agree: impl FnOnce(&str) -> Res<bool>,
) -> Res<Vec<(WebMode, bool)>> {
    let only = crate::settings::load(paths).only_mode();
    if let (Some(allowed), Some(requested)) = (only, trial)
        && allowed != requested
    {
        return err("POLICY", format!("Hồ sơ chỉ dùng {}.", allowed.name()));
    }
    if only == Some(WebMode::Think) {
        return Ok(vec![(WebMode::Think, false)]);
    }
    let mut project = Project::find(paths, dir)?;
    if matches!(browser::custom_mcp(paths), Some(CustomMcp::Missing | CustomMcp::NoTunnel)) {
        return err(
            "BLOCKED",
            "bạn đã báo tài khoản này không nối được MCP qua Tunnel. Nếu đã khác: ntl setup --custom-mcp tunnel",
        );
    }
    let modes: Vec<(WebMode, bool)> = WebMode::ALL
        .into_iter()
        .filter(|mode| only.is_none_or(|allowed| allowed == *mode))
        .map(|mode| (mode, relay::missing(paths, mode).is_none()))
        .filter(|(mode, verified)| go || *verified || trial == Some(*mode))
        .collect();
    if modes.is_empty() {
        return err(
            "MODE_UNVERIFIED",
            "chưa có chế độ nào được chứng minh đi và về thật trên tài khoản này, hoặc lời xác nhận đã hết hạn. Xem: ntl modes. \
             Thử một chế độ: ntl open --web --trial auto, hoặc --trial think",
        );
    }
    if !project.share_acknowledged {
        let shared = context::tracked(&project.root, &[])?;
        let mut top: Vec<&str> = shared.iter().filter_map(|f| f.split('/').next()).collect();
        top.dedup();
        top.truncate(20);
        let what = format!(
            "ChatGPT Web sẽ được đọc từng phần khi cần, trong {} tệp đã commit của {}: {}.\n\
             Không gồm tệp nhạy cảm như .env, khóa, credential, và tệp chưa commit. Yêu cầu bạn gõ cũng được gửi.\nĐồng ý chia sẻ",
            shared.len(),
            project.root.display(),
            top.join(", ")
        );
        if !agree(&what)? {
            return err("NEEDS_CONFIRM", format!("{what}? Chưa đồng ý, chưa có gì được gửi. Thêm --yes để đồng ý"));
        }
        project.share_acknowledged = true;
        project.save(paths)?;
    }
    Ok(modes)
}

/// The sessions OpenCode itself still has for this project, with their titles. Asked without a network. OpenCode counts
/// every clone of a repository as one project, so the directory decides.
pub fn sessions(paths: &Paths, project: &Project) -> Res<BTreeMap<String, String>> {
    let mut guard = Guard::new(paths, &project.root, Profile::Web)?;
    let checked = Checked::confirm(paths, &guard.opencode, &guard.home(), true)?;
    guard.opencode = checked.program().to_owned();
    guard.prepare()?;
    let _lease = checked.about_to_launch(paths, &guard.home())?;
    guard.no_foreign_config()?;
    let listed = guard.ask(Purpose::Session, &["session", "list", "--format", "json", "--max-count", "1000", "--standalone"])?;
    let Ok(listed) = serde_json::from_slice::<Vec<Value>>(&listed) else {
        return err(UNVERIFIED, "không đọc được danh sách phiên của OpenCode, ntl không đoán phiên nào còn");
    };
    let here = |s: &Value| s["directory"].as_str().is_some_and(|d| Path::new(d).starts_with(&project.root));
    let row = |s: &Value| Some((s["id"].as_str()?.to_string(), s["title"].as_str().unwrap_or("").to_string()));
    Ok(listed.iter().filter(|s| here(s)).filter_map(row).collect())
}

/// Returns OpenCode's exit code. `agree` asks the user about sharing, the first time.
pub fn open(paths: &Paths, dir: &Path, access: Access, args: &[String], agree: impl FnOnce(&str) -> Res<bool>) -> Res<u8> {
    let profile = match access {
        Access::Strict => Profile::Free,
        Access::Plan { .. } => Profile::Chatgpt,
        Access::Web { .. } => Profile::Web,
    };
    let chatgpt = profile == Profile::Chatgpt;
    let mut attempt = Attempt::begin(paths, profile)?;
    let ready = (|| {
        check_args(dir, args)?;
        if let Access::Plan { credits_off: false } = access {
            return err(
                UNVERIFIED,
                "ntl không đọc được cài đặt credit của tài khoản, nên không bảo đảm được đường này miễn phí. Mở ChatGPT, Settings, Usage, \
                 tắt việc ứng dụng khác dùng credit, rồi thêm --credits-off",
            );
        }
        if chatgpt {
            attempt.set("credit_policy", json!("user_observed: đã tắt"));
        }
        let mut guard = Guard::new(paths, dir, profile)?;
        if let Access::Web { trial, go, .. } = &access {
            guard.web = web_ready(paths, dir, *trial, go.is_some(), agree)?;
            let only = guard.web.first().filter(|_| guard.web.len() == 1).map(|(mode, _)| *mode);
            guard.first = only.or_else(|| go.as_ref().map(|g| g.mode));
        }
        guard.prepare()?;
        guard.verify(&mut attempt)?;
        let lease = if let Access::Web { browser, go, .. } = &access {
            if guard.web == [(WebMode::Think, false)] && crate::settings::load(paths).think_only {
                return Ok((guard, None));
            }
            let lease = browser::Lease::acquire(paths)?;
            if go.is_none() {
                if tunnel::configured(paths) {
                    lease.session().start_tunnel(paths)?;
                }
                if *browser {
                    browser::open(paths, false)?;
                }
            }
            Some(lease)
        } else {
            None
        };
        Ok((guard, lease))
    })();
    let windows = matches!(access, Access::Web { browser: true, .. });
    let started = ready.and_then(|(guard, lease)| {
        let binary_lease = guard.checked.as_ref().map(|checked| checked.about_to_launch(paths, &guard.home())).transpose()?;
        if chatgpt {
            eprintln!(
                "Lưu ý [AUTH_PLAN_UNSUPPORTED với Free]: OpenCode ghi luồng này cần Plus/Pro, người dùng Free báo lỗi 400.\n\
                 Đây là Responses API dùng hạn mức gói, không phải phiên ChatGPT Web. Phí: UNKNOWN."
            );
        }
        let mut command = if profile == Profile::Web {
            let ntl = std::env::current_exe().map_err(io("current_exe"))?;
            let mut c = guard.command(&ntl, Purpose::Session, false);
            #[cfg(debug_assertions)]
            if std::env::var_os("NTL_TEST_RESUME_MOCK").is_some() {
                c.env("NTL_TEST_RESUME_MOCK", "1");
            }
            if windows {
                c.env(web_host::WINDOWS, "1");
            }
            let confirmed: Vec<&str> = guard.web.iter().filter(|(_, sure)| *sure).map(|(mode, _)| mode.name()).collect();
            c.env("NTL_CONFIRMED", confirmed.join(","));
            if let Access::Web { go: Some(Go { mode, session: Some(session), .. }), .. } = &access {
                c.env(web_host::BEGIN, format!("{session}:{}", mode.name()));
            }
            c.arg("--root").arg(dir).args(["web-host", "--"]).arg(&guard.opencode);
            c
        } else {
            guard.command(&guard.opencode, Purpose::Session, chatgpt)
        };
        let child = command.args(args).arg("--standalone").spawn().map_err(io("opencode"))?;
        if let Some(lease) = &lease {
            let _ = lease.bind(child.id());
        }
        Ok((child, lease, binary_lease))
    });
    let (mut child, lease, _binary_lease) = match started {
        Ok(handles) => handles,
        Err(e) => {
            attempt.set("reason", json!({"code": e.code, "message": crate::policy::redact(&e.message)}));
            attempt.stage("rejected")?;
            return Err(e);
        }
    };
    // OpenCode is running now; losing the note about it must not take the session down.
    let _ = attempt.launched(profile);
    // Outside the namespace, so this is the one process of the session that can look after the tunnel.
    // Never joined: bringing a tunnel back can take a while, and leaving OpenCode must not wait for that.
    if let (Access::Web { browser, go, .. }, Some(lease), Ok(own), Ok(project)) =
        (access, lease.as_ref(), Paths::load(), Project::find(paths, dir))
    {
        let ticket = lease.session();
        let workspace = project.workspace_id;
        let mut tunnel_used = go.is_none() && tunnel::configured(&own);
        let mut recovery = browser.then(Recovery::new);
        std::thread::spawn(move || {
            let mut checked = Instant::now();
            let (mut wall, mut ran) = (now(), Instant::now());
            while ticket.active(&own) {
                let waiting = if recovery.is_some() || !tunnel_used && tunnel::configured(&own) {
                    relay::waiting(&own, &workspace)
                } else {
                    Vec::new()
                };
                if !tunnel_used && !waiting.is_empty() && tunnel::configured(&own) {
                    tunnel_used = ticket.start_tunnel(&own).is_ok();
                    checked = Instant::now();
                }
                // `Instant` stands still while the machine sleeps.
                if tunnel_used && now().saturating_sub(wall) > ran.elapsed().as_secs() + SLEPT_S {
                    let _ = ticket.woke_tunnel(&own);
                    checked = Instant::now();
                }
                (wall, ran) = (now(), Instant::now());
                if let Some(recovery) = &mut recovery {
                    recovery.tick(&own, &waiting);
                }
                std::thread::sleep(CARD_CHECK);
                if tunnel_used && checked.elapsed() >= TUNNEL_CHECK {
                    let _ = ticket.revive_tunnel(&own);
                    checked = Instant::now();
                }
            }
        });
    }
    let status = child.wait().map_err(io("opencode"))?;
    let code = status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(1);
    drop(lease);
    attempt.set("exit_code", json!(code));
    let _ = attempt.stage("exited");
    Ok(code as u8)
}

fn state(connections: &[Connection]) -> &'static str {
    match auth::chatgpt_only(connections) {
        Ok(Login::None) => "not_signed_in",
        Ok(Login::ChatgptOauth) => "chatgpt_oauth",
        Err(_) => "rejected",
    }
}

/// Reads the sign-ins of one ntl profile. A profile that was never used is not created just to look at it.
fn inspect(guard: &Guard) -> Res<Vec<Connection>> {
    if !guard.home().join("data").is_dir() {
        return Ok(vec![]);
    }
    guard.isolated()?;
    guard.version()?;
    guard.connections().or_else(|e| {
        let home = guard.home();
        err(e.code, format!("{}. Nếu kho đăng nhập này hỏng, đổi tên {} rồi đăng nhập lại", e.message, home.display()))
    })
}

pub fn auth_status(paths: &Paths, profile: Profile) -> Res<Value> {
    let guard = Guard::new(paths, &paths.state, profile)?;
    let found = inspect(&guard)?;
    Ok(
        json!({"profile": profile.name(), "state": state(&found), "connections": found.iter().map(Connection::describe).collect::<Vec<_>>()}),
    )
}

pub fn auth_login(paths: &Paths) -> Res<Value> {
    let guard = Guard::new(paths, &paths.state, Profile::Chatgpt)?;
    if auth::chatgpt_only(&inspect(&guard)?)? == Login::ChatgptOauth {
        return Ok(json!({"profile": "chatgpt", "state": "chatgpt_oauth", "changed": false}));
    }
    guard.prepare()?;
    guard.no_foreign_config()?;
    let args = ["auth", "login", OPENAI, "--method", SIGN_IN_METHOD, "--standalone"];
    let done = guard.command(&guard.opencode, Purpose::SignIn, true).args(args).status().map_err(io("opencode"))?;
    let after = inspect(&guard)?;
    if !done.success() || auth::chatgpt_only(&after)? != Login::ChatgptOauth {
        return err("BLOCKED", "chưa đăng nhập được. Không có phiên nào được mở");
    }
    evidence::account_changed(paths)?;
    Ok(json!({"profile": "chatgpt", "state": state(&after), "changed": true}))
}

/// Removes exactly one stored sign-in of an ntl profile, after `confirm` agreed to it.
pub fn auth_logout(
    paths: &Paths,
    profile: Profile,
    credential: Option<&str>,
    dry_run: bool,
    confirm: impl FnOnce(&str) -> Res<bool>,
) -> Res<Value> {
    let guard = Guard::new(paths, &paths.state, profile)?;
    let found = inspect(&guard)?;
    let report = |changed: bool, target: Option<&Connection>, left: &[Connection]| {
        json!({"profile": profile.name(), "dry_run": dry_run, "changed": changed, "target": target.map(Connection::describe),
            "state": state(left), "connections": left.iter().map(Connection::describe).collect::<Vec<_>>()})
    };
    let stored: Vec<&Connection> =
        found.iter().filter(|c| c.kind != Kind::Env && credential.is_none_or(|id| c.id == id)).collect();
    let target = match stored[..] {
        [] => return Ok(report(false, None, &found)),
        [one] => one,
        _ => {
            let list: Vec<String> = stored.iter().map(|c| format!("  {} {} {}", c.id, c.integration, c.kind.name())).collect();
            return err("NEEDS_CONFIRM", format!("có nhiều đăng nhập, chọn một bằng --credential:\n{}", list.join("\n")));
        }
    };
    if dry_run {
        return Ok(report(false, Some(target), &found));
    }
    let what = format!("Gỡ đăng nhập {} {} khỏi profile {} của ntl", target.integration, target.id, profile.name());
    if !confirm(&what)? {
        return err("NEEDS_CONFIRM", format!("{what}: chưa đồng ý, không đổi gì. Thêm --yes để đồng ý"));
    }
    let args = ["auth", "logout", &target.integration, &target.id, "--standalone"];
    // Only a ChatGPT grant has something to revoke at OpenAI. A key is removed without a network.
    let mut c = if target.kind == Kind::Oauth && target.integration == OPENAI {
        guard.no_foreign_config()?;
        guard.command(&guard.opencode, Purpose::SignIn, true)
    } else {
        guard.command(&guard.opencode, Purpose::Inspect, false)
    };
    c.args(args);
    let ran = capture(c);
    let left = inspect(&guard)?;
    if left.contains(target) {
        let why = ran.err().unwrap_or("không xóa");
        return err("BLOCKED", format!("opencode auth logout {why}, đăng nhập vẫn còn. Profile: {}", guard.home().display()));
    }
    evidence::account_changed(paths)?;
    Ok(report(true, Some(target), &left))
}
