//! Errors, hashing, atomic files and the git wrapper shared by every module.
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Res<T> = Result<T, NtlError>;

#[derive(Debug, Clone)]
pub struct NtlError {
    pub code: &'static str,
    pub message: String,
}

impl NtlError {
    /// 3 = rejected by policy, 4 = stale/conflict, 5 = tests failed, 6 = blocked, 1 = everything else.
    /// clap uses 2 for usage errors.
    pub fn exit_code(&self) -> u8 {
        match self.code {
            "POLICY" | "SECRET" | "PATH" | "PROTECTED" | "SCHEMA" | "PATCH" | "UNAUTHORIZED" | "NEEDS_CONFIRM" => 3,
            "STALE" | "ID_REUSE" | "BUSY" | "CONFLICT" | "RECOVERY" | "STATE" | "SESSION" => 4,
            "TEST_FAILED" => 5,
            "BLOCKED"
            | "BLOCKED_PERMISSION"
            | "NO_SANDBOX"
            | "NO_GIT"
            | "EXPIRED"
            | "NOT_TRUSTED"
            | "LIMIT"
            | "COST_GUARD_UNVERIFIED"
            | "MODE_UNAVAILABLE"
            | "MODE_UNVERIFIED" => 6,
            _ => 1,
        }
    }
}

pub fn err<T>(code: &'static str, message: impl Into<String>) -> Res<T> {
    Err(NtlError { code, message: message.into() })
}

pub fn io(what: impl std::fmt::Display) -> impl FnOnce(std::io::Error) -> NtlError {
    move |e| NtlError { code: "IO", message: format!("{what}: {e}") }
}

/// When a process started, in seconds.
pub fn started(pid: rustix::process::Pid) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{}/stat", pid.as_raw_nonzero())).ok()?;
    // The name in brackets may hold anything; the numbers begin behind it, and the start is the twentieth of them.
    let ticks: u64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
    let boot = fs::read_to_string("/proc/stat").ok()?;
    let boot: u64 = boot.lines().find_map(|l| l.strip_prefix("btime "))?.trim().parse().ok()?;
    Some(boot + ticks / rustix::param::clock_ticks_per_second())
}

pub fn now() -> u64 {
    now_ms() / 1000
}

pub fn now_ms() -> u64 {
    let real = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    // Tests move the clock of running processes through a file of seconds. Release builds have no such switch.
    let shift = std::env::var_os("NTL_CLOCK").filter(|_| cfg!(debug_assertions)).and_then(|f| fs::read_to_string(f).ok());
    match shift.and_then(|s| s.trim().parse::<i64>().ok()) {
        Some(seconds) => real.saturating_add_signed(seconds * 1000),
        None => real,
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn random_hex(bytes: usize) -> Res<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| NtlError { code: "IO", message: format!("getrandom: {e}") })?;
    Ok(hex(&buf))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub fn private_dir(path: &Path) -> Res<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path).map_err(io(path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(io(path.display()))
}

/// Write to a sibling temp file, fsync, then rename. Readers never see a partial file.
pub fn atomic_write(path: &Path, bytes: &[u8], mode: u32) -> Res<()> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", random_hex(6)?));
    let written = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        fs::File::open(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))?.sync_all()
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map_err(io(path.display()))
}

/// Makes directory changes outside `atomic_write` survive a power cut.
pub fn sync_dir(path: &Path) -> Res<()> {
    fs::File::open(path).and_then(|d| d.sync_all()).map_err(io(path.display()))
}

/// Ends the process at a named point, as a crash would. Only debug builds listen, for tests of what a crash leaves.
pub fn fault(point: &str) {
    if cfg!(debug_assertions) && std::env::var("NTL_FAULT").is_ok_and(|v| v == point) {
        std::process::exit(86);
    }
}

/// Fails at a named point, as a full disk would. Only debug builds listen.
pub fn broken(point: &str) -> Res<()> {
    if cfg!(debug_assertions) && std::env::var("NTL_BROKEN").is_ok_and(|v| v == point) {
        return err("IO", format!("{point}: No space left on device (os error 28)"));
    }
    Ok(())
}

pub fn git(dir: &Path, args: &[&str]) -> Res<Vec<u8>> {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.quotePath=false"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(io("git"))?;
    if !out.status.success() {
        let first = String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("").to_string();
        return err("GIT", format!("git {}: {first}", args.first().unwrap_or(&"")));
    }
    Ok(out.stdout)
}

pub fn git_text(dir: &Path, args: &[&str]) -> Res<String> {
    Ok(String::from_utf8_lossy(&git(dir, args)?).trim_end().to_string())
}

/// Keep the head and the tail, cutting on char boundaries.
pub fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut a = max / 3;
    while !text.is_char_boundary(a) {
        a -= 1;
    }
    let mut b = text.len() - (max - max / 3);
    while !text.is_char_boundary(b) {
        b += 1;
    }
    format!("{}\n… [đã cắt {} byte] …\n{}", &text[..a], b - a, &text[b..])
}
