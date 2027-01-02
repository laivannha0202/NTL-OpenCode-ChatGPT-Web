//! A visible browser window with a profile of its own, where the user signs in to ChatGPT by hand.
//!
//! ntl starts and stops the process and nothing else. There is no debugging port, no script in the page and no read of
//! the profile, so ntl cannot know who is signed in: everything about the account is the user's own word.
use crate::config::Paths;
use crate::guard::{KEEP_ENV, KEEP_NETWORK_ENV};
use crate::util::{Res, atomic_write, err, io, now, private_dir, random_hex, started};
use crate::windows;
use clap::ValueEnum;
use rustix::process::{Pid, PidfdFlags, Signal, getuid, pidfd_open, pidfd_send_signal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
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
    "brave-browser-stable",
    "brave-browser",
    "google-chrome-stable",
    "google-chrome",
    "chromium",
    "chromium-browser",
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
    #[serde(default)]
    managed: Option<ProcessIdentity>,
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

fn open_lock(path: &Path) -> Res<File> {
    OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path).map_err(io(path.display()))
}

/// Same lock as earlier releases; requests on the same profile must see the preceding launch.
fn lock(paths: &Paths) -> Res<File> {
    let file = open_lock(&paths.state.join("locks/browser.lock"))?;
    file.lock().map_err(io("browser.lock"))?;
    Ok(file)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProcessIdentity {
    pid: i32,
    boot: String,
    ticks: u64,
}

impl ProcessIdentity {
    pub(crate) fn read(pid: Pid) -> Option<Self> {
        let pid = pid.as_raw_nonzero().get();
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
        if matches!(fields.next()?, "Z" | "X" | "x") {
            return None;
        }
        Some(Self { pid, boot: boot_id()?, ticks: fields.nth(18)?.parse().ok()? })
    }

    pub(crate) fn pid(&self) -> Pid {
        Pid::from_raw(self.pid).expect("validated process ID")
    }

    pub(crate) fn live(&self) -> bool {
        Pid::from_raw(self.pid).is_some_and(|pid| Self::read(pid).as_ref() == Some(self))
    }

    pub(crate) fn signal(&self, signal: Signal) -> Res<bool> {
        if !self.live() {
            return Ok(false);
        }
        let fd = match pidfd_open(self.pid(), PidfdFlags::empty()) {
            Ok(fd) => fd,
            Err(rustix::io::Errno::SRCH) => return Ok(false),
            Err(e) => return Err(io("pidfd_open")(e.into())),
        };
        // Opening the descriptor and reading /proc are separate: reject a replacement in either gap.
        if !self.live() {
            return Ok(false);
        }
        match pidfd_send_signal(&fd, signal) {
            Ok(()) => Ok(true),
            Err(rustix::io::Errno::SRCH) => Ok(false),
            Err(e) => Err(io("pidfd_send_signal")(e.into())),
        }
    }
}

fn boot_id() -> Option<String> {
    Some(fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?.trim().to_owned())
}

#[derive(Serialize, Deserialize)]
struct SessionOwner {
    parent: ProcessIdentity,
    child: Option<ProcessIdentity>,
}

impl SessionOwner {
    fn live(&self) -> bool {
        self.parent.live() || self.child.as_ref().is_some_and(ProcessIdentity::live)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct IdleAt {
    boot: String,
    centiseconds: u64,
}

impl IdleAt {
    fn read() -> Option<Self> {
        // Kernel uptime includes suspend and is independent of changes to wall time.
        let uptime = fs::read_to_string("/proc/uptime").ok()?;
        let (seconds, fraction) = uptime.split_whitespace().next()?.split_once('.')?;
        let centiseconds = seconds.parse::<u64>().ok()?.checked_mul(100)?.checked_add(fraction.parse().ok()?)?;
        Some(Self { boot: boot_id()?, centiseconds })
    }

    fn elapsed(&self, now: &Self) -> Option<u64> {
        (self.boot == now.boot).then(|| now.centiseconds.checked_sub(self.centiseconds)).flatten()
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Leases {
    sessions: BTreeMap<String, SessionOwner>,
    idle: Option<IdleAt>,
}

impl Leases {
    fn path(paths: &Paths) -> PathBuf {
        paths.state.join("resource-leases-v1.json")
    }

    fn load(paths: &Paths) -> Res<Self> {
        let path = Self::path(paths);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| io(path.display())(e.into())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(io(path.display())(e)),
        }
    }

    fn save(&self, paths: &Paths) -> Res<()> {
        atomic_write(&Self::path(paths), &serde_json::to_vec(self).expect("serializable"), 0o600)
    }

    fn prune(&mut self) {
        self.sessions.retain(|_, owner| owner.live());
    }

    fn idle_due(&mut self, now: IdleAt, pending: bool, delay: u32) -> bool {
        if pending || !self.sessions.is_empty() {
            self.idle = None;
            return false;
        }
        if let Some(elapsed) = self.idle.as_ref().and_then(|at| at.elapsed(&now)) {
            return elapsed >= u64::from(delay) * 100;
        }
        self.idle = Some(now);
        false
    }
}

pub(crate) fn resource_lock(paths: &Paths) -> Res<File> {
    let lock = open_lock(&paths.state.join("locks/resources.lock"))?;
    lock.lock().map_err(io("resources.lock"))?;
    Ok(lock)
}

/// Unlike `any_busy`, also preserves an orphan that needs reconciliation.
pub(crate) fn pending(paths: &Paths) -> bool {
    crate::relay::all(paths).iter().any(|link| crate::relay::busy(link) || link.chat_may_be_busy())
}

pub(crate) fn live_leases(paths: &Paths) -> Res<usize> {
    Ok(Leases::load(paths)?.sessions.values().filter(|owner| owner.live()).count())
}

/// Serialize binding changes with lease creation. Invalidating an account epoch can otherwise hide open work.
pub(crate) fn binding_lock(paths: &Paths) -> Res<File> {
    let lock = resource_lock(paths)?;
    refuse_binding_change(paths)?;
    Ok(lock)
}

fn refuse_binding_change(paths: &Paths) -> Res<()> {
    if live_leases(paths)? != 0 || pending(paths) {
        return err("BUSY", "còn phiên NTL hoặc yêu cầu cần đối soát; chưa đổi liên kết profile");
    }
    Ok(())
}

pub(crate) fn lease_status(paths: &Paths) -> Value {
    let delay = crate::settings::load(paths).resource_idle_s;
    match live_leases(paths) {
        Ok(count) => json!({"sessions": count, "cleanup_after_s": delay}),
        Err(_) => json!({"sessions": null, "cleanup_after_s": delay, "status": "LEASE_STATE_UNREADABLE"}),
    }
}

/// The launching CLI owns a lease; the monitor only borrows a ticket and cannot prolong it.
pub struct Lease {
    paths: Paths,
    session: LeaseSession,
}

#[derive(Clone)]
pub struct LeaseSession(String);

impl Lease {
    pub fn acquire(paths: &Paths) -> Res<Self> {
        let _lock = resource_lock(paths)?;
        crate::profile::require_enabled(paths)?;
        let mut leases = Leases::load(paths)?;
        leases.prune();
        let session = LeaseSession(random_hex(16)?);
        let parent = ProcessIdentity::read(rustix::process::getpid())
            .ok_or_else(|| io("định danh phiên")(std::io::Error::other("không đọc được /proc")))?;
        leases.sessions.insert(session.0.clone(), SessionOwner { parent, child: None });
        leases.idle = None;
        // The worker cannot read state until the resource lock leaves this scope. A simultaneous worker exits
        // only while holding that lock, so a new acquire cannot miss the handoff.
        let mut worker = Command::new(std::env::current_exe().map_err(io("current_exe"))?);
        clean(&mut worker);
        worker
            .envs(paths.inherited())
            .arg("resource-worker")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let mut worker = worker.spawn().map_err(io("resource-worker"))?;
        // Reap redundant workers while OpenCode stays open.
        std::thread::spawn(move || {
            let _ = worker.wait();
        });
        leases.save(paths)?;
        Ok(Self { paths: paths.for_profile(&paths.profile), session })
    }

    pub fn bind(&self, pid: u32) -> Res<()> {
        let _lock = resource_lock(&self.paths)?;
        let mut leases = Leases::load(&self.paths)?;
        if let Some(owner) = leases.sessions.get_mut(&self.session.0) {
            owner.child = i32::try_from(pid).ok().and_then(Pid::from_raw).and_then(ProcessIdentity::read);
            leases.save(&self.paths)?;
        }
        Ok(())
    }

    pub fn session(&self) -> LeaseSession {
        self.session.clone()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let release = || {
            let _lock = resource_lock(&self.paths)?;
            let mut leases = Leases::load(&self.paths)?;
            if let Some(owner) = leases.sessions.get_mut(&self.session.0) {
                // If waiting for OpenCode failed, do not revoke its live lease with the launcher.
                if owner.child.as_ref().is_none_or(|child| !child.live()) {
                    leases.sessions.remove(&self.session.0);
                }
                leases.save(&self.paths)?;
            }
            Ok::<_, crate::util::NtlError>(())
        };
        let _ = release();
    }
}

impl LeaseSession {
    pub fn active(&self, paths: &Paths) -> bool {
        Leases::load(paths).is_ok_and(|leases| leases.sessions.get(&self.0).is_some_and(SessionOwner::live))
    }

    pub fn start_tunnel(&self, paths: &Paths) -> Res<()> {
        crate::tunnel::start_leased(paths, || self.active(paths))
    }

    pub fn revive_tunnel(&self, paths: &Paths) -> Res<()> {
        crate::tunnel::revive_leased(paths, || self.active(paths))
    }

    pub fn woke_tunnel(&self, paths: &Paths) -> Res<()> {
        crate::tunnel::woke_leased(paths, || self.active(paths))
    }
}

/// Runs outside the terminal's process group and the OpenCode sandbox, including after its launcher exits.
pub fn resource_worker(paths: &Paths) -> Res<Value> {
    let worker = open_lock(&paths.state.join("locks/resources-worker.lock"))?;
    let mut first = true;
    loop {
        let state_lock = resource_lock(paths)?;
        if first {
            match worker.try_lock() {
                Ok(()) => first = false,
                Err(fs::TryLockError::WouldBlock) => return Ok(json!({"worker": "already_running"})),
                Err(fs::TryLockError::Error(e)) => return Err(io("resources-worker.lock")(e)),
            }
        }
        let mut leases = Leases::load(paths)?;
        let delay = crate::settings::load(paths).resource_idle_s;
        let old_idle = leases.idle.clone();
        let old_count = leases.sessions.len();
        leases.prune();
        let due = if let (Some(delay), Some(clock)) = (delay, IdleAt::read()) {
            leases.idle_due(clock, leases.sessions.is_empty() && pending(paths), delay)
        } else {
            leases.idle = None;
            false
        };
        if old_idle != leases.idle || old_count != leases.sessions.len() {
            leases.save(paths)?;
        }
        if due && crate::tunnel::has_lease(paths) {
            crate::tunnel::cleanup_leased(paths)?;
        }
        if leases.sessions.is_empty() && (due || delay.is_none()) {
            // Release the singleton before allowing another acquisition to decide whether one is needed.
            drop(worker);
            drop(state_lock);
            return Ok(json!({"worker": "idle"}));
        }
        drop(state_lock);
        std::thread::sleep(Duration::from_secs(1));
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

fn profile_flag(profile: &Path) -> OsString {
    let mut flag = OsString::from("--user-data-dir=");
    flag.push(profile);
    flag
}

// Brave can rewrite argv as a single process title. A title alone is ambiguous
// (paths can contain spaces); require the profile's listening socket in this PID.
fn owns_singleton(pid: i32, profile: &Path) -> Option<bool> {
    let socket = fs::read_link(profile.join("SingletonSocket")).ok()?;
    let table = fs::read_to_string(format!("/proc/{pid}/net/unix")).ok()?;
    let inode = table.lines().find_map(|line| {
        let row = line.strip_suffix(socket.to_str()?)?.strip_suffix(' ')?;
        let mut fields = row.split_whitespace().skip(3);
        if fields.next()? != "00010000" || fields.next()? != "0001" || fields.next()? != "01" {
            return None;
        }
        let inode = fields.next()?.parse::<u64>().ok()?;
        fields.next().is_none().then_some(inode)
    })?;
    let target = PathBuf::from(format!("socket:[{inode}]"));
    Some(
        fs::read_dir(format!("/proc/{pid}/fd"))
            .ok()?
            .flatten()
            .any(|fd| fs::read_link(fd.path()).is_ok_and(|path| path == target)),
    )
}

fn title_matches(args: &[u8], exe: &Path, flag: &[u8]) -> bool {
    let Some(title) = args.strip_suffix(&[0]) else { return false };
    !title.contains(&0)
        && title
            .strip_prefix(exe.as_os_str().as_encoded_bytes())
            .and_then(|rest| rest.strip_prefix(b" "))
            .and_then(|rest| rest.strip_prefix(flag))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b" --"))
}

#[test]
fn brave_title_requires_exact_executable_and_first_profile_argument() {
    let matches = |args: &[u8]| title_matches(args, Path::new("/opt/brave"), b"--user-data-dir=/tmp/du an");
    assert!(matches(b"/opt/brave --user-data-dir=/tmp/du an --app=x\0"));
    assert!(!matches(b"/opt/brave --user-data-dir=/tmp/du an2 --app=x\0"));
    assert!(!matches(b"/opt/brave --title=x --user-data-dir=/tmp/du an\0"));
    assert!(!matches(b"/opt/brave --user-data-dir=/tmp/du an\0--app=x\0"));
    assert!(!matches(b"/opt/other --user-data-dir=/tmp/du an\0"));
}

/// The browser that holds the profile. Chromium names it in `SingletonLock`; a crash leaves the name behind, and the
/// number may since belong to anything, so the process must also carry our profile on its command line.
fn running(profile: &Path) -> Option<ProcessIdentity> {
    let target = fs::read_link(profile.join("SingletonLock")).ok()?;
    let (host, pid) = target.to_str()?.rsplit_once('-')?;
    if fs::read_to_string("/proc/sys/kernel/hostname").ok()?.trim() != host {
        return None;
    }
    let pid: i32 = pid.parse().ok()?;
    let process = ProcessIdentity::read(Pid::from_raw(pid)?)?;
    let args = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let flag = profile_flag(profile);
    if fs::metadata(format!("/proc/{pid}")).ok()?.uid() != getuid().as_raw() {
        return None;
    }
    let ours = args.split(|b| *b == 0).any(|a| a == flag.as_encoded_bytes())
        || (title_matches(&args, &fs::read_link(format!("/proc/{pid}/exe")).ok()?, flag.as_encoded_bytes())
            && owns_singleton(pid, profile)?);
    (ours && process.live()).then_some(process)
}

pub fn is_running(paths: &Paths) -> bool {
    running(&profile(paths)).is_some()
}

/// When the running browser started, in seconds. A card heard before that went with the browser before this one.
pub fn since(paths: &Paths) -> Option<u64> {
    started(running(&profile(paths))?.pid())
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
fn show_locked(paths: &Paths, state: &mut State, asked: Option<&Path>, what: Show) -> Res<bool> {
    desktop()?;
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
        if wait(START_LIMIT, || !matches!(child.try_wait(), Ok(None))) {
            return Ok(false);
        }
        return err("BUSY", "profile chưa tiếp nhận cửa sổ; không thử mở thêm");
    }
    let mut ended = None;
    let mut observed = None;
    wait(START_LIMIT, || {
        ended = ended.or(child.try_wait().ok().flatten());
        observed = running(&profile);
        observed.is_some() || ended.is_some_and(|status| !status.success())
    });
    let Some(process) = observed else {
        if ended.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        return err(
            "BLOCKED",
            format!("{} không mở được cửa sổ. Thử trình duyệt khác: ntl setup --browser <tệp>", browser.display()),
        );
    };
    // A command can hand off to an external Chrome/Brave that appeared while we were running.
    // Count ownership only when the primary process is the child we spawned, not a reuse.
    state.managed = (asked.is_none()
        && matches!(what, Show::App(_) | Show::Restore { .. })
        && process.pid as u32 == child.id()
        && ended.is_none())
    .then_some(process);
    state.browser = Some(browser);
    state.launches += 1;
    save(paths, state)?;
    Ok(true)
}

pub fn open(paths: &Paths, plugins: bool) -> Res<Value> {
    let _lock = lock(paths)?;
    let mut state = load(paths);
    let started = show_locked(paths, &mut state, None, Show::Page(if plugins { PLUGINS_URL } else { HOME_URL }))?;
    let mut report = status(paths);
    report["started"] = json!(started);
    Ok(report)
}

/// Starts the window with the tabs it had, chats included. An open window is left alone. Returns whether it started.
pub fn restore(paths: &Paths, home: bool) -> Res<bool> {
    let _lock = lock(paths)?;
    show_locked(paths, &mut load(paths), None, Show::Restore { home })
}

/// A window we can point back to, not proof of *tab* ownership or permission to close.
#[derive(Clone, Serialize, Deserialize)]
pub struct ChatWindow {
    process: ProcessIdentity,
    id: u32,
    marker: String,
}

impl ChatWindow {
    fn pid(&self, paths: &Paths) -> Option<i32> {
        (running(&profile(paths)).as_ref() == Some(&self.process)).then_some(self.process.pid)
    }

    /// `None` when closed, the XID was reused, or there is no X server to ask.
    pub fn hidden(&self, paths: &Paths) -> Option<bool> {
        windows::hidden(self.pid(paths)?, self.id, &self.marker)
    }

    pub fn wake(&self, paths: &Paths) -> bool {
        self.pid(paths).is_some_and(|pid| windows::wake(pid, self.id, &self.marker))
    }
}

/// Opens one address in a new window, `alone` without tabs and address bar. The window is returned when it can be told
/// from the others.
pub fn chat(paths: &Paths, url: &str, alone: bool) -> Res<Option<ChatWindow>> {
    let _lock = lock(paths)?;
    let mut state = load(paths);
    let started = show_locked(paths, &mut state, None, if alone { Show::App(url) } else { Show::Page(url) })?;
    let Some(process) = state.managed.filter(|_| started && alone) else { return Ok(None) };
    let mut found = None;
    wait(Duration::from_secs(10), || match windows::of(process.pid) {
        Some(all) if all.is_empty() => !process.live(),
        Some(all) => {
            if let [window] = all.as_slice() {
                found = Some(*window);
            }
            true
        }
        None => true,
    });
    let Some(id) = found else { return Ok(None) };
    let marker = random_hex(16)?;
    Ok((process.live() && windows::mark(process.pid, id, &marker)).then_some(ChatWindow { process, id, marker }))
}

/// Asks the browser to quit, so it saves its session. Never touches a browser that ntl's profile does not name.
pub fn close(paths: &Paths) -> Res<Value> {
    let _lock = lock(paths)?;
    let profile = profile(paths);
    let Some(process) = running(&profile) else { return Ok(json!({"running": false, "closed": false})) };
    let closed = process.signal(Signal::TERM)?;
    if !wait(STOP_LIMIT, || !process.live()) {
        return err("BUSY", "trình duyệt chưa đóng, có thể nó đang hỏi bạn. Hãy tự đóng cửa sổ của ntl");
    }
    Ok(json!({"running": running(&profile).is_some(), "closed": closed}))
}

/// Deletes the sign-in and everything else the window stored.
pub fn forget(paths: &Paths, confirm: impl FnOnce(&str) -> Res<bool>) -> Res<Value> {
    let _binding = binding_lock(paths)?;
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
    let process = running(&profile);
    let mut lease = lease_status(paths);
    lease["ownership"] = json!(match process.as_ref() {
        Some(p) if state.managed.as_ref() == Some(p) => "MANAGED_PROCESS",
        Some(_) => "BORROWED",
        None => "NONE",
    });
    lease["window_cleanup"] = json!(if process.is_some() { "RETAINED_TAB_OWNERSHIP_UNVERIFIED" } else { "NO_PROCESS" });
    json!({
        "lease": lease,
        "running": process.is_some(), "pid": process.map(|p| p.pid), "browser": state.browser, "profile": profile,
        "launches": state.launches, "login": login(&state),
        "account": state.account.as_ref().map(|s| s.value), "account_at": state.account.as_ref().map(|s| s.at),
        "sign_in_survived_reopen": if state.kept_sign_in { "USER_CONFIRMED" } else { "UNKNOWN" },
        "custom_mcp": state.custom_mcp.as_ref().map(|s| s.value), "custom_mcp_at": state.custom_mcp.as_ref().map(|s| s.at),
        "confirmed_by": if state.account.is_some() { "user_observed" } else { "none" }, "next": next(&state, crate::tunnel::configured(paths)),
    })
}

/// What the user reported about their account, for `ntl modes` and `ntl doctor`.
pub fn custom_mcp(paths: &Paths) -> Option<CustomMcp> {
    load(paths).custom_mcp.map(|s| s.value)
}

/// Safe to run again at any point: it records what the user says, then opens the window if something is still needed.
pub fn setup(paths: &Paths, asked: Option<&Path>, account: Option<Account>, mcp: Option<CustomMcp>) -> Res<Value> {
    let _binding = (account.is_some() || mcp.is_some()).then(|| resource_lock(paths)).transpose()?;
    let _lock = lock(paths)?;
    let mut state = load(paths);
    let launch = state.launches;
    if (account.is_some() || mcp.is_some()) && launch == 0 {
        return err("STATE", "cửa sổ của ntl chưa mở lần nào nên chưa có gì để xác nhận. Chạy: ntl setup");
    }
    let account_changed = account.is_some_and(|value| state.account.as_ref().map(|s| s.value) != Some(value));
    let mcp_changed = mcp.is_some_and(|value| state.custom_mcp.as_ref().map(|s| s.value) != Some(value));
    if let Some(value) = account {
        let earlier = state.account.as_ref().is_some_and(|s| s.value == value && (s.launch < launch || state.kept_sign_in));
        state.kept_sign_in = earlier && value != Account::SignedOut;
        if account_changed {
            // Another account may be allowed something else.
            state.custom_mcp = None;
        }
        state.account = Some(Seen { value, at: now(), launch });
    }
    if let Some(value) = mcp {
        if !matches!(state.account, Some(Seen { value: Account::Free | Account::Other, .. })) {
            return err("STATE", "hãy xác nhận tài khoản trước: ntl setup --account free");
        }
        state.custom_mcp = Some(Seen { value, at: now(), launch });
    }
    if account_changed || mcp_changed {
        refuse_binding_change(paths)?;
        crate::evidence::account_changed(paths)?;
    }
    if account.is_some() || mcp.is_some() {
        save(paths, &state)?;
    }
    drop(_binding);
    let done = state.custom_mcp.is_some() && matches!(state.account, Some(Seen { value: Account::Free, .. }));
    let mut started = false;
    if !done {
        let page = if state.account.as_ref().is_some_and(|s| s.value == Account::Free) { PLUGINS_URL } else { HOME_URL };
        // An answer about the page in front of the user needs no second copy of that page.
        if account != Some(Account::SignedOut) || running(&profile(paths)).is_none() {
            started = show_locked(paths, &mut state, asked, Show::Page(page))?;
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
