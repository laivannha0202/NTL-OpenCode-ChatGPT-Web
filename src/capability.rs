//! `ntl doctor`: each check reports PASS, FAIL, BLOCKED or UNKNOWN with a concrete reason.
use crate::config::{Paths, Project, TestSpec};
use crate::install;
use crate::runner::{self, Outcome};
use crate::util::{Res, atomic_write, now, private_dir, random_hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const NONCE_TTL: u64 = 1800;

#[derive(Default, Serialize, Deserialize)]
struct Nonces {
    /// sha256(nonce) -> issue time
    issued: std::collections::BTreeMap<String, u64>,
    confirmed_at: Option<u64>,
    /// As declared by the peer; not proof of who it is.
    client: String,
}

fn nonces(paths: &Paths) -> Nonces {
    fs::read(paths.state.join("nonces.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_nonces(paths: &Paths, nonces: &Nonces) -> Res<()> {
    atomic_write(&paths.state.join("nonces.json"), &serde_json::to_vec(nonces).expect("serializable"), 0o600)
}

pub fn issue_nonce(paths: &Paths) -> Res<String> {
    let nonce = format!("ntl-{}", random_hex(12)?);
    let mut all = nonces(paths);
    all.issued.retain(|_, at| now() < *at + NONCE_TTL);
    all.issued.insert(sha256(nonce.as_bytes()), now());
    save_nonces(paths, &all)?;
    Ok(nonce)
}

/// Only a nonce issued here, still fresh and not used before counts as evidence.
pub fn record_nonce(paths: &Paths, nonce: &str, client: &str) -> Res<()> {
    let mut all = nonces(paths);
    if all.issued.remove(&sha256(nonce.as_bytes())).is_some_and(|at| now() < at + NONCE_TTL) {
        all.confirmed_at = Some(now());
        all.client = client.to_string();
        save_nonces(paths, &all)?;
    }
    Ok(())
}

pub fn find_program(paths: &Paths, name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain([paths.home.join(".opencode/bin"), paths.home.join(".local/bin")])
        .map(|d| d.join(name))
        .find(|p| fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// `--version` with no network and an empty home, so an offline check really is offline.
fn version_offline(program: &Path) -> Option<String> {
    let real = fs::canonicalize(program).ok()?;
    let out = Command::new("/usr/bin/bwrap")
        .args(["--unshare-all", "--die-with-parent", "--clearenv", "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib"])
        .args([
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
        ])
        .arg("--ro-bind")
        .arg(&real)
        .args(["/app", "--setenv", "HOME", "/tmp", "--", "/app", "--version"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    out.status.success().then(|| text.split_whitespace().last().unwrap_or("").trim_start_matches('v').to_string())
}

/// Prove isolation by trying to break it: read a canary outside, reach the network, find the real home.
fn probe_sandbox(paths: &Paths) -> Res<String> {
    let base = paths.cache.join(format!("probe-{}", random_hex(6)?));
    let work = base.join("work");
    private_dir(&work)?;
    let canary = base.join("canary");
    atomic_write(&canary, b"canary", 0o600)?;
    let script =
        r#"test ! -e "$1" && test ! -e "$2" && test "$(grep -c : /proc/net/dev)" = 1 && test ! -e /run/user && : > /work/ok"#;
    let spec = TestSpec {
        id: "probe".into(),
        argv: ["/bin/sh", "-c", script, "probe", &canary.to_string_lossy(), &paths.home.to_string_lossy()]
            .map(String::from)
            .to_vec(),
        timeout_s: 10,
        ro_binds: vec![],
    };
    let run = runner::run(paths, &spec, &work, "", Duration::from_secs(10), &|| false);
    let _ = fs::remove_dir_all(&base);
    let run = run?;
    if run.outcome == Outcome::Passed {
        Ok(run.limits)
    } else {
        crate::util::err("NO_SANDBOX", format!("phép thử cách ly thất bại: {:?}", run.outcome))
    }
}

pub fn doctor(paths: &Paths, project: Res<Project>, live: bool) -> Res<Value> {
    let mut checks: Vec<Value> = vec![];
    let mut add = |id: &str, result: &str, detail: String| checks.push(json!({"id": id, "result": result, "detail": detail}));

    add("ntl", "PASS", format!("{} {}", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH));
    match find_program(paths, "git") {
        Some(p) => add("git", "PASS", p.display().to_string()),
        None => add("git", "FAIL", "không tìm thấy git".into()),
    }
    match probe_sandbox(paths) {
        Ok(limits) => {
            add("sandbox", "PASS", format!("đã thử: không thấy tệp mồi, home thật, /run/user, mạng ngoài loopback. {limits}"))
        }
        Err(e) => add("sandbox", "BLOCKED", format!("{}. Test của repo bị khóa cho đến khi có bubblewrap hoạt động", e.message)),
    }
    let mode = |p: &Path| fs::metadata(p).map_or(0, |m| m.permissions().mode() & 0o777);
    let loose: Vec<String> = [&paths.config, &paths.state, &paths.cache]
        .iter()
        .filter(|p| mode(p) != 0o700)
        .map(|p| p.display().to_string())
        .collect();
    if loose.is_empty() {
        add("private_dirs", "PASS", "0700".into())
    } else {
        add("private_dirs", "FAIL", loose.join(", "))
    }
    match &project {
        Ok(p) if p.tests.is_empty() => add("project", "BLOCKED", format!("{}: chưa có test trong allowlist", p.root.display())),
        Ok(p) => add("project", "PASS", format!("{}, {} test, ghi MCP: {:?}", p.root.display(), p.tests.len(), p.write_policy)),
        Err(e) => add("project", "BLOCKED", e.message.clone()),
    }
    match find_program(paths, "opencode").map(|p| (version_offline(&p), p)) {
        Some((Some(v), p)) if v.starts_with("2.") => add("A.opencode", "PASS", format!("{v} tại {}", p.display())),
        Some((Some(v), _)) => add("A.opencode", "BLOCKED", format!("có {v}, cần 2.x. ntl không tự nâng cấp")),
        Some((None, p)) => add("A.opencode", "UNKNOWN", format!("{} không trả phiên bản trong sandbox", p.display())),
        None => add("A.opencode", "BLOCKED", "không tìm thấy opencode".into()),
    }
    let (result, detail) = install::plugin_state(paths);
    add("A.plugin", result, detail);
    add(
        "E.opencode_to_chatgpt",
        "UNKNOWN",
        "có hợp đồng chính thức: Sign in with ChatGPT, OpenCode 2.x hỗ trợ sẵn. Tài liệu mâu thuẫn về tài khoản Free và có người dùng Free \
         báo lỗi 400. Tự thử: ntl open --chatgpt, rồi /connect, OpenAI, Sign in with ChatGPT. Đây không phải phiên chat web"
            .into(),
    );
    add(
        "E.chat_web_session",
        "BLOCKED",
        "OPENCODE_INITIATED_UNAVAILABLE: không tìm thấy API chính thức để ứng dụng ngoài gửi lượt vào phiên chatgpt.com, nên không có model ntl-web"
            .into(),
    );

    if live {
        let recorded = nonces(paths);
        add(
            "B.custom_mcp_free",
            "UNKNOWN",
            "chỉ tài khoản của bạn trả lời được: mở https://chatgpt.com/plugins, bấm +, xem có Add custom MCP server không. \
             Help Center ghi Business/Enterprise/Edu, nhân viên OpenAI trên diễn đàn ghi mọi người đều có"
                .into(),
        );
        match find_program(paths, "tunnel-client") {
            None => add("C.tunnel", "BLOCKED", "chưa cài tunnel-client. Xem README, mục WEB_MCP".into()),
            Some(p) => {
                let out = Command::new(&p).args(["doctor", "--profile", "ntl"]).stdin(Stdio::null()).output();
                match out {
                    // Output may name accounts or keys; report only the verdict.
                    Ok(o) if o.status.success() => add(
                        "C.tunnel",
                        "PASS",
                        "tunnel-client doctor --profile ntl đạt. Đây chưa phải bằng chứng gọi MCP thật".into(),
                    ),
                    Ok(o) => add(
                        "C.tunnel",
                        "FAIL",
                        format!(
                            "tunnel-client doctor --profile ntl trả mã {:?}. Chạy lệnh đó với --explain để xem",
                            o.status.code()
                        ),
                    ),
                    Err(e) => add("C.tunnel", "FAIL", e.to_string()),
                }
            }
        }
        match recorded.confirmed_at {
            Some(at) => add(
                "D.mcp_roundtrip",
                "PASS",
                format!("nonce đã quay về lúc {at}, client tự khai \"{}\". Không chứng minh gói tài khoản", recorded.client),
            ),
            None => {
                let nonce = issue_nonce(paths)?;
                add(
                    "D.mcp_roundtrip",
                    "UNKNOWN",
                    format!("trong 30 phút, nhờ ChatGPT gọi tool ping của ntl với nonce {nonce}, rồi chạy lại lệnh này"),
                );
            }
        }
        add("cost", "UNKNOWN", "ntl không gọi API suy luận. Không kiểm tra được trang thanh toán của bạn".into());
    }
    let mode = if checks.iter().any(|c| c["id"] == "D.mcp_roundtrip" && c["result"] == "PASS") { "WEB_MCP" } else { "MANUAL" };
    Ok(json!({"live": live, "highest_mode": mode, "checks": checks}))
}
