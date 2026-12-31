//! Runs one allowlisted argv inside bubblewrap: no network, no home, no secrets, bounded resources.
use crate::config::{Paths, TestSpec};
use crate::policy;
use crate::util::{Res, clip, err, io, private_dir, sha256};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const MEMORY: &str = "4G";
const TASKS: u32 = 256;
const KEEP_HEAD: usize = 64 * 1024;
const KEEP_TAIL: usize = 192 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    Failed,
    Timeout,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRun {
    pub test_id: String,
    pub outcome: Outcome,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    /// Redacted and clipped.
    pub output: String,
    pub fingerprint: String,
    pub limits: String,
    /// Hash of the diff the test ran against.
    pub tree: String,
    pub at: u64,
}

fn cgroup_available() -> bool {
    Command::new("systemd-run")
        .args(["--user", "--scope", "-q", "-p", "MemoryMax=64M", "-p", "TasksMax=8", "--", "/usr/bin/true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn check_binds<'a>(paths: &Paths, binds: impl Iterator<Item = &'a PathBuf>) -> Res<()> {
    for bind in binds {
        let real = std::fs::canonicalize(bind).map_err(io(bind.display()))?;
        let private = [&paths.config, &paths.state, &paths.opencode, &paths.home.join(".ssh"), &paths.home.join(".gnupg")];
        if paths.home.starts_with(&real) || private.iter().any(|p| real.starts_with(p) || p.starts_with(&real)) {
            return err("POLICY", format!("ro_binds quá rộng hoặc chứa dữ liệu riêng: {}", bind.display()));
        }
    }
    Ok(())
}

/// `work` is a disposable copy; the sandbox may write to it without affecting the worktree.
pub fn run(
    paths: &Paths,
    spec: &TestSpec,
    work: &Path,
    tree: &str,
    limit: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Res<TestRun> {
    let Some(warm) = &spec.warm else { return sandboxed(paths, spec, work, None, tree, limit, cancelled) };
    check_binds(paths, std::iter::once(warm))?;
    // Copied before the clock of the test starts, and thrown away with whatever the test did to it.
    let mut name = work.file_name().unwrap_or_default().to_os_string();
    name.push("-cache");
    let cache = work.with_file_name(name);
    let _ = std::fs::remove_dir_all(&cache);
    private_dir(&cache)?;
    let copied = Command::new("cp")
        .args(["-a", "--reflink=auto", "--"])
        .arg(warm.join("."))
        .arg(&cache)
        .stdin(Stdio::null())
        .output()
        .map_err(io("cp"))
        .and_then(|out| {
            if out.status.success() {
                Ok(())
            } else {
                err("IO", format!("không chép được cache {}: {}", warm.display(), String::from_utf8_lossy(&out.stderr).trim()))
            }
        });
    let result = copied.and_then(|()| sandboxed(paths, spec, work, Some(&cache), tree, limit, cancelled));
    let _ = std::fs::remove_dir_all(&cache);
    result
}

/// Fill `spec.warm` itself by running the spec with it writable. Only for building a cache from code ntl just copied.
pub fn fill(paths: &Paths, spec: &TestSpec, work: &Path) -> Res<TestRun> {
    check_binds(paths, spec.warm.iter())?;
    let limit = Duration::from_secs(spec.timeout_s);
    sandboxed(paths, spec, work, spec.warm.as_deref(), "", limit, &|| false)
}

fn sandboxed(
    paths: &Paths,
    spec: &TestSpec,
    work: &Path,
    cache: Option<&Path>,
    tree: &str,
    limit: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Res<TestRun> {
    check_binds(paths, spec.ro_binds.iter())?;
    if !Path::new("/usr/bin/bwrap").exists() {
        return err("NO_SANDBOX", "thiếu bubblewrap, không chạy mã của repo ngoài sandbox");
    }
    let timeout = limit.min(Duration::from_secs(spec.timeout_s));
    let cgroup = cgroup_available();
    let mut cmd = if cgroup {
        let mut c = Command::new("systemd-run");
        c.args(["--user", "--scope", "-q", "--collect"]);
        c.args(["-p", &format!("MemoryMax={MEMORY}"), "-p", "MemorySwapMax=0", "-p", &format!("TasksMax={TASKS}")]);
        c.args(["--", "/usr/bin/bwrap"]);
        c
    } else {
        Command::new("/usr/bin/bwrap")
    };
    cmd.args(["--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--cap-drop", "ALL"]);
    cmd.args(["--ro-bind", "/usr", "/usr"]);
    for dir in ["bin", "sbin", "lib", "lib64"] {
        let host = Path::new("/").join(dir);
        if let Ok(target) = std::fs::read_link(&host) {
            cmd.arg("--symlink").arg(target).arg(host);
        } else if host.exists() {
            cmd.arg("--ro-bind").arg(&host).arg(&host);
        }
    }
    for file in ["/etc/ld.so.cache", "/etc/alternatives"] {
        cmd.args(["--ro-bind-try", file, file]);
    }
    cmd.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--dir", "/tmp/home"]);
    let mut path = String::new();
    for bind in &spec.ro_binds {
        cmd.arg("--ro-bind").arg(bind).arg(bind);
        path.push_str(&format!("{}:{}/bin:", bind.display(), bind.display()));
    }
    path.push_str("/usr/bin:/bin");
    cmd.arg("--bind").arg(work).args(["/work", "--chdir", "/work"]);
    if let Some(cache) = cache {
        cmd.arg("--bind").arg(cache).args(["/cache", "--setenv", "CARGO_TARGET_DIR", "/cache/target"]);
    }
    for (k, v) in
        [("PATH", path.as_str()), ("HOME", "/tmp/home"), ("LANG", "C.UTF-8"), ("CI", "1"), ("PYTHONDONTWRITEBYTECODE", "1")]
    {
        cmd.args(["--setenv", k, v]);
    }
    // Applied inside the new user namespace, so NPROC counts only sandbox processes.
    cmd.args(["--", "/usr/bin/prlimit", &format!("--nproc={TASKS}"), "--fsize=268435456", "--nofile=1024", "--core=0"]);
    cmd.arg(format!("--cpu={}", timeout.as_secs().max(1) * 4));
    if !cgroup {
        cmd.arg("--as=4294967296");
    }
    cmd.arg("--").args(&spec.argv);

    let (mut reader, writer) = std::io::pipe().map_err(io("pipe"))?;
    cmd.stdin(Stdio::null()).stdout(writer.try_clone().map_err(io("pipe"))?).stderr(writer).process_group(0);
    let started = Instant::now();
    let mut child = cmd.spawn().map_err(io("bwrap"))?;
    drop(cmd); // closes our copies of the pipe's write end
    let output = std::thread::spawn(move || {
        let (mut head, mut tail, mut buf) = (Vec::new(), Vec::new(), [0u8; 16 * 1024]);
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            let room = (KEEP_HEAD - head.len()).min(n);
            head.extend_from_slice(&buf[..room]);
            tail.extend_from_slice(&buf[room..n]);
            if tail.len() > 2 * KEEP_TAIL {
                tail.drain(..tail.len() - KEEP_TAIL);
            }
        }
        head.extend_from_slice(&tail);
        head
    });

    let mut stopped = None;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(io("wait"))? {
            break status;
        }
        if stopped.is_none() {
            stopped = if cancelled() {
                Some(Outcome::Cancelled)
            } else if started.elapsed() >= timeout {
                Some(Outcome::Timeout)
            } else {
                None
            };
            if stopped.is_some() {
                // bwrap is PID 1's parent: killing the group tears down the whole PID namespace.
                if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
                    let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let duration_ms = started.elapsed().as_millis() as u64;
    let text = policy::redact(&String::from_utf8_lossy(&output.join().unwrap_or_default()));
    let outcome = stopped.unwrap_or(if status.success() { Outcome::Passed } else { Outcome::Failed });
    if status.code() == Some(1) && text.starts_with("bwrap: ") {
        return err("NO_SANDBOX", format!("bubblewrap không dựng được sandbox: {}", clip(&text, 300)));
    }
    Ok(TestRun {
        test_id: spec.id.clone(),
        outcome,
        exit_code: status.code(),
        duration_ms,
        fingerprint: fingerprint(&text, outcome),
        output: clip(&text, 6000),
        limits: format!(
            "bwrap unshare-all, không mạng, {timeout:?}, {TASKS} tiến trình, RAM {MEMORY} ({})",
            if cgroup { "cgroup" } else { "RLIMIT_AS mỗi tiến trình" }
        ),
        tree: tree.to_string(),
        at: crate::util::now(),
    })
}

/// Same failure, ignoring timings and addresses.
fn fingerprint(text: &str, outcome: Outcome) -> String {
    static NOISE: OnceLock<Regex> = OnceLock::new();
    let noise =
        NOISE.get_or_init(|| Regex::new(r"0x[0-9a-fA-F]+|\b\d+(?:\.\d+)?\s?(?:ms|s|sec|seconds)\b").expect("static pattern"));
    sha256(format!("{outcome:?}\n{}", noise.replace_all(text, "#")).as_bytes())
}
