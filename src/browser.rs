//! A visible browser window with a profile of its own, where the user signs in to ChatGPT by hand.
//!
//! ntl starts and stops the process and nothing else. There is no debugging port, no script in the page and no read of
//! the profile, so ntl cannot know who is signed in: everything about the account is the user's own word.
use crate::config::Paths;
use crate::guard::{KEEP_ENV, KEEP_NETWORK_ENV};
use crate::util::{Res, atomic_write, err, io, now, private_dir};
use crate::windows;
use clap::ValueEnum;
use rustix::process::{Pid, Signal, getuid, kill_process};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HOME_URL: &str = "https://chatgpt.com/";
const PLUGINS_URL: &str = "https://chatgpt.com/plugins";
/// Installed by the system first: those get security updates. ntl never downloads a browser.
const BROWSERS: &[&str] = &[
    "google-chrome-stable",
    "google-chrome",
    "chromium",
    "chromium-browser",
    "brave-browser-stable",
    "brave-browser",
    "microsoft-edge-stable",
];
/// The user works in a terminal on top of this window, and the card has to go on asking there. Chromium would treat a
/// covered window or a tab in the back as asleep and all but stop its timers.
const AWAKE: &[&str] = &[
    "--disable-backgrounding-occluded-windows",
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    // A minimized window otherwise gets one timer a minute after five minutes.
    "--disable-features=IntensiveWakeUpThrottling",
];
const START_LIMIT: Duration = Duration::from_secs(20);
const STOP_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Account {
    /// Đã đăng nhập, tài khoản cá nhân gói Free
    Free,
    /// Đã đăng nhập nhưng là gói trả phí hoặc workspace Business, Enterprise, Edu
    Other,
    /// Trang đang đòi đăng nhập
    SignedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum CustomMcp {
    /// Có Add custom MCP server và trong Connection có Tunnel
    Tunnel,
    /// Có Add custom MCP server nhưng không có Tunnel
    NoTunnel,
    /// Không có Add custom MCP server
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Seen<T> {
    value: T,
    at: u64,
    /// Which start of the browser the user was looking at.
    launch: u64,
}

/// What survives between commands. Nothing here comes from the profile or from a page.
#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    browser: Option<PathBuf>,
    #[serde(default)]
    launches: u64,
    #[serde(default)]
    account: Option<Seen<Account>>,
    /// The user was still signed in after the window had been closed and opened again.
    #[serde(default)]
    kept_sign_in: bool,
    #[serde(default)]
    custom_mcp: Option<Seen<CustomMcp>>,
    /// Where the ntl plugin is on the site, copied by the user from its page.
    #[serde(default)]
    plugin: Option<String>,
}

fn dir(paths: &Paths) -> PathBuf {
    paths.data.join("browser")
}

pub fn profile(paths: &Paths) -> PathBuf {
    dir(paths).join("chatgpt")
}

fn load(paths: &Paths) -> State {
    fs::read(paths.state.join("browser.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(paths: &Paths, state: &State) -> Res<()> {
    atomic_write(&paths.state.join("browser.json"), &serde_json::to_vec_pretty(state).expect("serializable"), 0o600)
}

/// Held while deciding whether to start or stop, so two setups cannot both start a browser on one profile.
fn lock(paths: &Paths) -> Res<File> {
    let path = paths.state.join("locks/browser.lock");
    let file = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => {
            err("BUSY", "một lệnh ntl khác đang mở hoặc đóng cửa sổ này. Chờ nó xong rồi chạy lại")
        }
        Err(fs::TryLockError::Error(e)) => Err(io(path.display())(e)),
    }
}

/// Every directory from ntl's own data directory down must be a real one of ours before a sign-in is stored in it.
fn prepare(paths: &Paths) -> Res<PathBuf> {
    let profile = profile(paths);
    for path in [&paths.data, &dir(paths), &profile] {
        match fs::symlink_metadata(path) {
            Ok(m) if !m.is_dir() || m.uid() != getuid().as_raw() => {
                return err(
                    "POLICY",
                    format!("{} là symlink hoặc không thuộc về bạn. ntl không lưu đăng nhập ở đó", path.display()),
                );
            }
            _ => private_dir(path)?,
        }
    }
    Ok(profile)
}

fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn find(paths: &Paths, state: &State, asked: Option<&Path>) -> Res<PathBuf> {
    if let Some(path) = asked {
        let path = fs::canonicalize(path).map_err(io(path.display()))?;
        return if executable(&path) { Ok(path) } else { err("BLOCKED", format!("{} không chạy được", path.display())) };
    }
    if let Some(path) = state.browser.as_ref().filter(|p| executable(p)) {
        return Ok(path.clone());
    }
    BROWSERS
        .iter()
        .filter_map(|name| crate::capability::find_program(paths, name))
        // A snap cannot reach a hidden directory in the home, which is where the profile lives.
        .find(|p| !p.starts_with("/snap") && fs::canonicalize(p).is_ok_and(|real| !real.ends_with("snap")))
        .map_or_else(
            || err("BLOCKED", "không tìm thấy Chrome, Chromium, Brave hay Edge. Chỉ đường dẫn: ntl setup --browser <tệp>"),
            Ok,
        )
}

fn version(browser: &Path) -> Option<String> {
    let mut c = Command::new(browser);
    clean(&mut c);
    let out = c.arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty() && text.len() < 200).then_some(text)
}

/// The browser gets a desktop session and proxies. Keys in the user's environment stay behind.
fn clean(c: &mut Command) {
    c.env_clear().envs(std::env::vars_os().filter(|(k, _)| {
        k.to_str().is_some_and(|k| {
            KEEP_ENV.contains(&k)
                || KEEP_NETWORK_ENV.contains(&k)
                || k.starts_with("LC_")
                || [
                    "XDG_CONFIG_HOME",
                    "XDG_CACHE_HOME",
                    "XDG_DATA_HOME",
                    "XDG_DATA_DIRS",
                    "XDG_CONFIG_DIRS",
                    "XDG_CURRENT_DESKTOP",
                ]
                .contains(&k)
        })
    }));
}

fn profile_flag(profile: &Path) -> String {
    format!("--user-data-dir={}", profile.display())
}

/// The browser that holds the profile. Chromium names it in `SingletonLock`; a crash leaves the name behind, and the
/// number may since belong to anything, so the process must also carry our profile on its command line.
fn running(profile: &Path) -> Option<Pid> {
    let target = fs::read_link(profile.join("SingletonLock")).ok()?;
    let pid: i32 = target.to_str()?.rsplit('-').next()?.parse().ok()?;
    let args = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let flag = profile_flag(profile);
    // Some builds rewrite their command line with spaces instead of NUL.
    let ours =
        args.split(|b| *b == 0).any(|a| a == flag.as_bytes()) || String::from_utf8_lossy(&args).contains(&format!("{flag} "));
    let owner = fs::metadata(format!("/proc/{pid}")).ok()?.uid();
    (ours && owner == getuid().as_raw()).then(|| Pid::from_raw(pid)).flatten()
}

pub fn is_running(paths: &Paths) -> bool {
    running(&profile(paths)).is_some()
}

fn wait(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    while !done() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

fn desktop() -> Res<()> {
    if getuid().is_root() {
        return err("POLICY", "không chạy trình duyệt bằng root. Dùng tài khoản thường");
    }
    if ["DISPLAY", "WAYLAND_DISPLAY"].iter().all(|v| std::env::var_os(v).is_none_or(|v| v.is_empty())) {
        return err("BLOCKED", "phiên này không có màn hình, ví dụ SSH. Mở terminal trên desktop của máy rồi chạy: ntl setup");
    }
    Ok(())
}

/// Fixtures only. A release build always goes to the official site.
fn address(official: &str) -> String {
    match std::env::var("NTL_BROWSER_URL").ok().filter(|_| cfg!(debug_assertions)) {
        Some(fixture) => official.replacen(HOME_URL, &fixture, 1),
        None => official.into(),
    }
}

/// What to do with the window.
#[derive(Clone, Copy)]
enum Show<'a> {
    /// A new window with this page.
    Page(&'a str),
    /// A window of its own for one chat, which can be told from every other window.
    App(&'a str),
    /// The tabs of last time, plus the start page for whoever needs a new chat. Nothing if the window is open.
    Restore { home: bool },
}

/// Returns whether the browser had to be started.
fn show(paths: &Paths, state: &mut State, asked: Option<&Path>, what: Show) -> Res<bool> {
    desktop()?;
    let _lock = lock(paths)?;
    let profile = prepare(paths)?;
    let before = running(&profile);
    if before.is_some() && matches!(what, Show::Restore { .. }) {
        return Ok(false);
    }
    let browser = find(paths, state, asked)?;
    if before.is_some() && asked.is_some() && state.browser.as_ref() != Some(&browser) {
        return err("STATE", "cửa sổ đang mở bằng trình duyệt khác. Chạy ntl browser close trước");
    }
    let mut c = Command::new(&browser);
    clean(&mut c);
    // Its own process group: Ctrl-C in the terminal must not take the window down.
    c.arg(profile_flag(&profile))
        .args(["--no-first-run", "--no-default-browser-check", "--hide-crash-restore-bubble"])
        .args(AWAKE);
    match what {
        Show::Page(url) => c.arg("--new-window").arg(address(url)),
        Show::App(url) => c.arg(format!("--app={}", address(url))),
        Show::Restore { home } => c.arg("--restore-last-session").args(home.then(|| address(HOME_URL))),
    };
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let mut child = c.spawn().map_err(io(browser.display()))?;
    if before.is_some() {
        // With the profile in use, this second process hands its address over and exits.
        wait(START_LIMIT, || !matches!(child.try_wait(), Ok(None)));
        return Ok(false);
    }
    let mut ended = None;
    let up = wait(START_LIMIT, || {
        ended = ended.or(child.try_wait().ok().flatten());
        running(&profile).is_some() || ended.is_some()
    });
    if !up || running(&profile).is_none() {
        if ended.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        return err(
            "BLOCKED",
            format!("{} không mở được cửa sổ. Thử trình duyệt khác: ntl setup --browser <tệp>", browser.display()),
        );
    }
    state.browser = Some(browser);
    state.launches += 1;
    save(paths, state)?;
    Ok(true)
}

pub fn open(paths: &Paths, plugins: bool) -> Res<Value> {
    let mut state = load(paths);
    let started = show(paths, &mut state, None, Show::Page(if plugins { PLUGINS_URL } else { HOME_URL }))?;
    let mut report = status(paths);
    report["started"] = json!(started);
    Ok(report)
}

/// Starts the window with the tabs it had, chats included. An open window is left alone. Returns whether it started.
pub fn restore(paths: &Paths, home: bool) -> Res<bool> {
    show(paths, &mut load(paths), None, Show::Restore { home })
}

/// One chat window ntl opened. The number means something only while the same browser runs.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWindow {
    pid: i32,
    id: u32,
    /// Holds this chat and nothing else. A window with tabs may hold something of the user's by now.
    #[serde(default)]
    alone: bool,
}

impl ChatWindow {
    fn pid(self, paths: &Paths) -> Option<i32> {
        running(&profile(paths)).map(|p| p.as_raw_nonzero().get()).filter(|pid| *pid == self.pid)
    }

    /// `None` when it is closed, or when there is no X server to ask.
    pub fn hidden(self, paths: &Paths) -> Option<bool> {
        windows::hidden(self.pid(paths)?, self.id)
    }

    pub fn wake(self, paths: &Paths) -> bool {
        self.pid(paths).is_some_and(|pid| windows::wake(pid, self.id))
    }

    pub fn close(self, paths: &Paths) -> bool {
        self.alone && self.pid(paths).is_some_and(|pid| windows::close(pid, self.id))
    }
}

/// Opens one address in a new window, `alone` without tabs and address bar. The window is returned when it can be told
/// from the others.
pub fn chat(paths: &Paths, url: &str, alone: bool) -> Res<Option<ChatWindow>> {
    let now = || running(&profile(paths)).map(|p| p.as_raw_nonzero().get());
    let before = now().and_then(windows::of).unwrap_or_default();
    show(paths, &mut load(paths), None, if alone { Show::App(url) } else { Show::Page(url) })?;
    let Some(pid) = now() else { return Ok(None) };
    let mut found = None;
    wait(Duration::from_secs(10), || match windows::of(pid) {
        Some(all) => {
            found = all.into_iter().find(|w| !before.contains(w));
            found.is_some()
        }
        None => true,
    });
    Ok(found.map(|id| ChatWindow { pid, id, alone }))
}

/// The plugin's id from the address of its own page, and nothing else that such an address could carry.
fn plugin_id(url: &str) -> Option<&str> {
    let id = url.trim().strip_prefix(PLUGINS_URL)?.strip_prefix('/')?;
    ((4..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))).then_some(id)
}

/// Opens the page of the ntl app in a window of its own, at the address OpenAI documents for that. `false` when the user
/// has not said where the plugin is, or the window could not be opened.
pub fn home(paths: &Paths) -> bool {
    let Some(id) = load(paths).plugin else { return false };
    chat(paths, &format!("{PLUGINS_URL}/{id}/app/ntl_home"), true).is_ok()
}

/// Asks the browser to quit, so it saves its session. Never touches a browser that ntl's profile does not name.
pub fn close(paths: &Paths) -> Res<Value> {
    let _lock = lock(paths)?;
    let profile = profile(paths);
    let Some(pid) = running(&profile) else { return Ok(json!({"running": false, "closed": false})) };
    kill_process(pid, Signal::TERM).map_err(|e| io("đóng trình duyệt")(e.into()))?;
    if !wait(STOP_LIMIT, || running(&profile).is_none()) {
        return err("BUSY", "trình duyệt chưa đóng, có thể nó đang hỏi bạn. Hãy tự đóng cửa sổ của ntl");
    }
    Ok(json!({"running": false, "closed": true}))
}

/// Deletes the sign-in and everything else the window stored.
pub fn forget(paths: &Paths, confirm: impl FnOnce(&str) -> Res<bool>) -> Res<Value> {
    let _lock = lock(paths)?;
    let profile = profile(paths);
    if running(&profile).is_some() {
        return err("STATE", "cửa sổ còn mở. Chạy trước: ntl browser close");
    }
    let what = format!("Xóa profile trình duyệt của ntl, gồm cả đăng nhập ChatGPT: {}", profile.display());
    if !confirm(&what)? {
        return err("NEEDS_CONFIRM", format!("{what}: chưa đồng ý, không xóa gì. Thêm --yes để đồng ý"));
    }
    let existed = fs::symlink_metadata(&profile).is_ok();
    if existed {
        // On a symlink this removes nothing behind it and fails.
        fs::remove_dir_all(&profile).map_err(io(profile.display()))?;
    }
    let state = State { browser: load(paths).browser, ..State::default() };
    save(paths, &state)?;
    // Whoever signs in next starts from nothing.
    crate::evidence::account_changed(paths)?;
    Ok(json!({"removed": existed, "profile": profile}))
}

fn login(state: &State) -> &'static str {
    match state.account.as_ref().map(|s| s.value) {
        Some(Account::Free | Account::Other) => "USER_CONFIRMED",
        Some(Account::SignedOut) => "LOGIN_REQUIRED",
        None => "UNKNOWN",
    }
}

fn next(state: &State, tunnel: bool) -> &'static str {
    match (state.account.as_ref().map(|s| s.value), state.custom_mcp.as_ref().map(|s| s.value)) {
        (None | Some(Account::SignedOut), _) => "đăng nhập ChatGPT Free trong cửa sổ vừa mở, rồi chạy: ntl setup --account free",
        (Some(Account::Other), _) => "đổi sang tài khoản Free cá nhân trong cửa sổ của ntl, rồi chạy: ntl setup --account free",
        (_, None) => {
            "mở trang Plugins bằng ntl browser open --plugins, bấm dấu +, xem có Add custom MCP server và Connection, Tunnel không, \
             rồi chạy: ntl setup --custom-mcp tunnel, no-tunnel hoặc missing"
        }
        (_, Some(CustomMcp::Tunnel)) if tunnel => "đã sẵn sàng. Trong thư mục dự án: ntl go auto, hoặc ntl go think",
        (_, Some(CustomMcp::Tunnel)) => {
            "tài khoản có đủ mục để nối ntl. Làm theo docs/tunnel.vi.md, rồi: ntl tunnel setup <tunnel_id>, ntl open --web --trial auto"
        }
        (_, Some(_)) => "tài khoản này không nối được ntl qua Tunnel. Dùng luồng dán tay: ntl open rồi /ntl",
    }
}

pub fn status(paths: &Paths) -> Value {
    let state = load(paths);
    let profile = profile(paths);
    let pid = running(&profile);
    json!({
        "running": pid.is_some(), "pid": pid.map(Pid::as_raw_nonzero), "browser": state.browser, "profile": profile,
        "launches": state.launches, "login": login(&state),
        "account": state.account.as_ref().map(|s| s.value), "account_at": state.account.as_ref().map(|s| s.at),
        "sign_in_survived_reopen": if state.kept_sign_in { "USER_CONFIRMED" } else { "UNKNOWN" },
        "custom_mcp": state.custom_mcp.as_ref().map(|s| s.value), "custom_mcp_at": state.custom_mcp.as_ref().map(|s| s.at),
        "plugin_known": state.plugin.is_some(),
        "confirmed_by": if state.account.is_some() { "user_observed" } else { "none" }, "next": next(&state, crate::tunnel::configured(paths)),
    })
}

/// What the user reported about their account, for `ntl modes` and `ntl doctor`.
pub fn custom_mcp(paths: &Paths) -> Option<CustomMcp> {
    load(paths).custom_mcp.map(|s| s.value)
}

/// Safe to run again at any point: it records what the user says, then opens the window if something is still needed.
pub fn setup(
    paths: &Paths,
    asked: Option<&Path>,
    account: Option<Account>,
    mcp: Option<CustomMcp>,
    plugin: Option<&str>,
) -> Res<Value> {
    let mut state = load(paths);
    let launch = state.launches;
    if let Some(url) = plugin {
        let Some(id) = plugin_id(url) else {
            return err("SCHEMA", format!("cần đúng địa chỉ trang của plugin ntl, dạng {PLUGINS_URL}/<id>. Chưa lưu gì"));
        };
        state.plugin = Some(id.into());
        save(paths, &state)?;
        let mut report = status(paths);
        report["plugin_saved"] = json!(true);
        return Ok(report);
    }
    if (account.is_some() || mcp.is_some()) && launch == 0 {
        return err("STATE", "cửa sổ của ntl chưa mở lần nào nên chưa có gì để xác nhận. Chạy: ntl setup");
    }
    if let Some(value) = account {
        let earlier = state.account.as_ref().is_some_and(|s| s.value == value && (s.launch < launch || state.kept_sign_in));
        state.kept_sign_in = earlier && value != Account::SignedOut;
        if value == Account::SignedOut || state.account.as_ref().is_some_and(|s| s.value != value) {
            // Another account may be allowed something else, and open runs belonged to the old one.
            state.custom_mcp = None;
            state.plugin = None;
            crate::evidence::account_changed(paths)?;
        }
        state.account = Some(Seen { value, at: now(), launch });
    }
    if let Some(value) = mcp {
        if !matches!(state.account, Some(Seen { value: Account::Free | Account::Other, .. })) {
            return err("STATE", "hãy xác nhận tài khoản trước: ntl setup --account free");
        }
        state.custom_mcp = Some(Seen { value, at: now(), launch });
    }
    if account.is_some() || mcp.is_some() {
        save(paths, &state)?;
    }
    let done = state.custom_mcp.is_some() && matches!(state.account, Some(Seen { value: Account::Free, .. }));
    let mut started = false;
    if !done {
        let page = if state.account.as_ref().is_some_and(|s| s.value == Account::Free) { PLUGINS_URL } else { HOME_URL };
        // An answer about the page in front of the user needs no second copy of that page.
        if account != Some(Account::SignedOut) || running(&profile(paths)).is_none() {
            started = show(paths, &mut state, asked, Show::Page(page))?;
        }
    }
    let program = |name: &str| crate::capability::find_program(paths, name).is_some();
    let mut report = status(paths);
    report["started"] = json!(started);
    report["browser_version"] = json!(state.browser.as_deref().and_then(version));
    report["session"] = json!(std::env::var("XDG_SESSION_TYPE").ok());
    report["opencode"] = json!(program("opencode"));
    report["bubblewrap"] = json!(program("bwrap"));
    Ok(report)
}
