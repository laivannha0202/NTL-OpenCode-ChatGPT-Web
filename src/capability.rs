//! `ntl doctor`: each check reports PASS, FAIL, BLOCKED or UNKNOWN with a concrete reason.
use crate::browser;
use crate::config::{Paths, Project, TestSpec, WebMode};
use crate::evidence;
use crate::guard;
use crate::install;
use crate::relay;
use crate::runner::{self, Outcome};
use crate::util::{Res, atomic_write, err, private_dir, random_hex};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Start our own server the way tunnel-client does and speak the protocol to it.
fn self_test(root: &Path) -> Result<usize, String> {
    use std::io::{BufRead, BufReader, Write};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .arg("--root")
        .arg(root)
        .args(["mcp", "serve"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (mut stdin, stdout) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18",
        "capabilities": {}, "clientInfo": {"name": "ntl-doctor", "version": env!("CARGO_PKG_VERSION")}}});
    let sent = writeln!(stdin, "{hello}")
        .and_then(|()| writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})))
        .and_then(|()| writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})));
    let mut lines = BufReader::new(stdout).lines();
    let mut next = || lines.next().and_then(Result::ok).and_then(|l| serde_json::from_str::<Value>(&l).ok());
    let (first, second) = if sent.is_ok() { (next(), next()) } else { (None, None) };
    drop(stdin);
    let _ = child.wait();
    match (first, second.as_ref().and_then(|v| v["result"]["tools"].as_array())) {
        (Some(hello), Some(tools)) if hello["result"]["serverInfo"]["name"] == "ntl" => Ok(tools.len()),
        _ => Err("server không trả lời đúng giao thức".into()),
    }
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
        err("NO_SANDBOX", format!("phép thử cách ly thất bại: {:?}", run.outcome))
    }
}

/// Read-only. `run` names the MCP run to judge when a project has several open.
pub fn doctor(paths: &Paths, project: Res<Project>, live: bool, run: Option<&str>) -> Res<Value> {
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
    if let Ok(p) = &project {
        match self_test(&p.root) {
            Ok(n) => add("mcp.local_stdio", "PASS", format!("initialize và tools/list đạt, {n} tool. Chỉ là máy này tự gọi")),
            Err(e) => add("mcp.local_stdio", "FAIL", e),
        }
    }
    let guard = guard::last_report(paths);
    add(
        "cost_guard",
        match (guard["isolation"].as_str(), guard["stage"].as_str()) {
            (Some("loopback_only"), _) => "PASS",
            (_, Some("rejected")) => "BLOCKED",
            _ => "UNKNOWN",
        },
        format!(
            "lần ntl open gần nhất: {} {}. {}",
            guard["mode"].as_str().unwrap_or(""),
            guard["stage"].as_str().unwrap_or(""),
            guard["reason"]["message"].as_str().or(guard["coverage"].as_str()).unwrap_or("")
        ),
    );
    add(
        "E.opencode_to_chatgpt",
        "BLOCKED",
        "AUTH_PLAN_UNSUPPORTED: Sign in with ChatGPT của OpenCode ghi cần Plus hoặc Pro, người dùng Free báo lỗi 400. Help Center lại ghi \
         công cụ mã nguồn mở dùng được với mọi tài khoản. ntl chưa thử. Đây là Responses API, không phải phiên chat web"
            .into(),
    );
    for mode in [WebMode::Auto, WebMode::Think] {
        let proof = relay::proof(paths, mode);
        let (result, detail) = match (proof.answered_at, relay::verified(paths, mode)) {
            (None, _) => {
                ("UNKNOWN", format!("MODE_UNVERIFIED: chưa có lượt thật nào. Thử: ntl open --web --trial {}", mode.name()))
            }
            (Some(_), false) => ("UNKNOWN", "MODE_UNVERIFIED: đã có lượt thật, chưa xác nhận đúng chế độ. Xem: ntl modes".into()),
            (Some(_), true) => ("OBSERVED", "lượt thật đã đi và về, chế độ do bạn xác nhận".into()),
        };
        add(&format!("E.web_{}", mode.name()), result, detail);
    }
    let window = browser::status(paths);
    add(
        "browser",
        if window["login"] == "USER_CONFIRMED" { "OBSERVED" } else { "UNKNOWN" },
        format!(
            "đăng nhập: {}. Custom MCP: {}",
            window["login"].as_str().unwrap_or(""),
            window["custom_mcp"].as_str().unwrap_or("chưa xem")
        ),
    );

    let mut current = Value::Null;
    if live {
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
        let mut source = json!("none");
        match project.as_ref().map_err(|e| e.message.clone()).map(|p| evidence::select(paths, &p.workspace_id, run)) {
            Err(why) => add("D.mcp_run", "BLOCKED", why),
            Ok(Err(e)) => add("D.mcp_run", "UNKNOWN", e.message),
            Ok(Ok(None)) => {
                let old = if paths.state.join("nonces.json").exists() {
                    " Xác nhận của bản 0.3 không còn giá trị."
                } else {
                    ""
                };
                add("D.mcp_run", "UNKNOWN", format!("dự án này chưa có lượt MCP nào. Thử trên repo mồi: ntl probe start.{old}"));
            }
            Ok(Ok(Some(found))) => {
                let text = |key: &str| found[key].as_str().unwrap_or("").to_string();
                let valid = found["state"] != "INVALID";
                for step in found["steps"].as_array().into_iter().flatten() {
                    let (id, ok) = (step["id"].as_str().unwrap_or(""), valid && step["result"] == "PASS");
                    let detail = format!("lượt {}, nguồn gọi: {}", text("run_id"), text("origin"));
                    add(&format!("mcp.{id}"), if ok { "PASS" } else { "UNKNOWN" }, detail);
                }
                let chain = matches!(found["state"].as_str(), Some("COMPLETE" | "ATTESTED"));
                add(
                    "D.mcp_run",
                    if chain { "PASS" } else { "UNKNOWN" },
                    format!(
                        "chuỗi cục bộ: {}. {}{}",
                        text("state"),
                        found["reason"].as_str().map_or(String::new(), |r| format!("{r}. ")),
                        text("next")
                    ),
                );
                source = found["source"].clone();
                current = found;
            }
        }
        // Never PASS: the protocol does not say who called, and the user's word is not a check.
        for id in ["mcp.chatgpt_origin", "mcp.free_plan"] {
            match (source == "user_observed", current["origin"] == "mock") {
                (_, true) => add(id, "UNKNOWN", "MOCK: client thử, không phải ChatGPT".into()),
                (true, _) => add(id, "OBSERVED", "user_observed: chính bạn xác nhận, ntl không kiểm chứng được".into()),
                _ => add(id, "UNKNOWN", "giao thức không cho biết ai gọi".into()),
            }
        }
        add("cost", "UNKNOWN", "ntl không gọi API suy luận. Không kiểm tra được trang thanh toán của bạn".into());
    }
    let web_mcp = current["state"] == "ATTESTED" && current["origin"] != "mock";
    let last = project.ok().and_then(|p| evidence::last_success(paths, &p.workspace_id));
    Ok(json!({"live": live, "highest_mode": if web_mcp { "WEB_MCP" } else { "MANUAL" }, "checks": checks,
        "run": current, "last_success": last}))
}
