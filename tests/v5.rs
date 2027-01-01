//! V5: the browser window, the relay between OpenCode and a chat, and the server that carries it. No ChatGPT here:
//! `scripts/web_test.py` drives the same path through a real OpenCode and a real browser.
mod common;
use common::{Env, Mcp, sha};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

const LINK: &str = "0123456789abcdef";

fn relay(env: &Env) -> PathBuf {
    env.dir.join("state/ntl/relay").join(LINK)
}

/// A link as `ntl web-host` leaves it after a request, and the task that belongs to it.
fn queued(env: &Env, mode: &str) -> Value {
    let task = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "--mode", mode, "sửa calc.py"]).json;
    let state: Value = serde_json::from_slice(
        &fs::read(env.dir.join(format!("state/ntl/tasks/{}/state.json", task["task_id"].as_str().unwrap()))).unwrap(),
    )
    .unwrap();
    fs::create_dir_all(relay(env)).unwrap();
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    write(
        env,
        &json!({"schema_version": 1, "link_id": LINK, "workspace_id": state["workspace_id"], "session": "ses_a", "mode": mode,
            "created_at": at, "code_at": at, "account_epoch": "", "code_sha256": sha(b"code"), "card": null,
            "turn": {"id": "t1", "key": "k", "state": "QUEUED", "text": "xin chào", "token_sha256": sha(b"turn"),
                "task_id": task["task_id"], "deadline": at + 600, "answer": null, "answer_sha256": null}}),
    );
    task
}

fn write(env: &Env, link: &Value) {
    fs::write(relay(env).join("link.json"), link.to_string()).unwrap();
}

fn read(env: &Env) -> Value {
    serde_json::from_slice(&fs::read(relay(env).join("link.json")).unwrap()).unwrap()
}

fn open(mcp: &mut Mcp) -> String {
    let result = mcp.request("tools/call", json!({"name": "open_relay", "arguments": {"code": format!("{LINK}.code")}}));
    result["result"]["_meta"]["ntl/card"].as_str().unwrap().to_string()
}

fn reply(mcp: &mut Mcp, text: &str) -> Result<Value, String> {
    mcp.call("submit_reply", json!({"turn_token": format!("{LINK}.turn"), "text": text}))
}

#[test]
fn a_request_leaves_once_even_when_the_card_is_opened_again() {
    let env = Env::ready(&[]);
    queued(&env, "auto");
    let mut mcp = Mcp::with(&env, &["mcp", "serve", "--web", "--mock"], "it");
    // Nobody can have read the token yet, so an answer now is made up.
    assert_eq!(reply(&mut mcp, "bịa"), Err("STATE".into()));
    let first = open(&mut mcp);
    let mut link = read(&env);
    link["code_sha256"] = json!(sha(b"code"));
    link["code_at"] = link["created_at"].clone();
    write(&env, &link);
    let second = open(&mut mcp);
    assert_eq!(mcp.call("relay_next", json!({"card": first})), Err("CLOSED".into()), "the older card stops working");
    assert_eq!(mcp.call("relay_next", json!({"card": second})).unwrap()["text"], "xin chào");
    // The server dies before the card reports back. The outcome is unknown, so nothing is posted again.
    mcp.kill();
    let mut mcp = Mcp::with(&env, &["mcp", "serve", "--web", "--mock"], "it");
    assert_eq!(mcp.call("relay_next", json!({"card": second})).unwrap(), json!({"turn_id": null, "busy": true}));
    let turn = read(&env)["turn"].clone();
    assert_eq!((&turn["state"], &turn["text"]), (&json!("DELIVERY_UNKNOWN"), &Value::Null), "gone from the file");
    // It did arrive after all: the answer still counts, once.
    assert_eq!(reply(&mut mcp, "xong").unwrap()["replayed"], false);
    assert_eq!(reply(&mut mcp, "xong").unwrap()["replayed"], true);
    assert_eq!(reply(&mut mcp, "khác"), Err("ID_REUSE".into()));
    let late = mcp.call("relay_sent", json!({"card": second, "turn_id": "t1", "outcome": "accepted"})).unwrap();
    assert_eq!((late["open"].as_bool(), read(&env)["turn"]["state"].as_str()), (Some(false), Some("ANSWERED")));
    mcp.close();
}

#[test]
fn an_answer_is_refused_after_cancel_deadline_or_account_change() {
    let env = Env::ready(&[]);
    queued(&env, "auto");
    let mut mcp = Mcp::with(&env, &["mcp", "serve", "--web", "--mock"], "it");
    let card = open(&mut mcp);
    mcp.call("relay_next", json!({"card": card})).unwrap();
    let delivered = read(&env);
    for (change, code) in [
        (json!({"state": "CANCELLED"}), "STALE"),
        (json!({"deadline": 1}), "EXPIRED"),
        (json!({"token_sha256": sha(b"other")}), "STALE"),
    ] {
        let mut link = delivered.clone();
        link["turn"].as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        write(&env, &link);
        assert_eq!(reply(&mut mcp, "muộn"), Err(code.into()));
        assert_eq!(read(&env)["turn"]["answer"], Value::Null);
    }
    write(&env, &delivered);
    fs::write(env.dir.join("state/ntl/account-epoch"), "khác").unwrap();
    assert_eq!(reply(&mut mcp, "muộn"), Err("UNAUTHORIZED".into()));
    mcp.close();
}

#[test]
fn an_answer_is_cleaned_and_closes_the_task_to_chatgpt() {
    let env = Env::ready(&[]);
    let task = queued(&env, "auto");
    let token = common::token(&task);
    let mut mcp = Mcp::with(&env, &["mcp", "serve", "--web", "--mock"], "it");
    let card = open(&mut mcp);
    mcp.call("relay_next", json!({"card": card})).unwrap();
    assert!(mcp.call("project_summary", json!({"task_token": token})).is_ok());
    reply(&mut mcp, "a\u{1b}[2Jb\u{202e}c\n\tsk-abcdefghijklmnopqrstuvwx").unwrap();
    assert_eq!(read(&env)["turn"]["answer"], "a[2Jbc\n\t[ĐÃ CHE]");
    assert_eq!(mcp.call("project_summary", json!({"task_token": token})), Err("UNAUTHORIZED".into()));
    assert_eq!(env.ntl(&["status"]).json["status"], "PAUSED");
    mcp.close();
}

#[test]
fn a_mock_turn_proves_nothing_and_a_wrong_mode_is_not_verified() {
    let env = Env::ready(&[]);
    let modes = |env: &Env| env.ntl(&["modes"]).json["modes"].clone();
    for (flags, real) in [(vec!["mcp", "serve", "--web", "--mock"], false), (vec!["mcp", "serve", "--web"], true)] {
        env.ntl(&["cancel"]);
        queued(&env, "auto");
        let mut mcp = Mcp::with(&env, &flags, "it");
        let card = open(&mut mcp);
        if real {
            // ChatGPT is still writing about the card it just opened, and would refuse a message.
            assert_eq!(mcp.call("relay_next", json!({"card": card})).unwrap(), json!({"turn_id": null, "busy": false}));
            fs::write(env.dir.join("clock"), "26").unwrap();
        }
        mcp.call("relay_next", json!({"card": card})).unwrap();
        reply(&mut mcp, "x").unwrap();
        mcp.close();
        assert_eq!(modes(&env)[0]["real_answer_at"].is_u64(), real);
        assert_eq!(modes(&env)[0]["in_models"], false, "an answer alone does not show the mode");
    }
    let saw = |mode: &str| env.ntl(&["modes", "--trial", "auto", "--saw", mode]).json["modes"][0]["in_models"].clone();
    assert_eq!(saw("think"), false);
    assert_eq!(saw("auto"), true);
    assert_eq!(modes(&env)[1]["in_models"], false);
    assert_eq!(env.ntl(&["modes", "--trial", "think", "--saw", "think"]).json["error"], "STATE");
    fs::write(env.dir.join("state/ntl/account-epoch"), "khác").unwrap();
    assert_eq!(modes(&env)[0]["in_models"], false);
}

#[test]
fn two_real_transport_think_requests_without_per_message_proof_stay_local() {
    for _ in 0..2 {
        let env = Env::ready(&[]);
        queued(&env, "think");
        let mut mcp = Mcp::with(&env, &["mcp", "serve", "--web"], "it");
        let card = open(&mut mcp);
        fs::write(env.dir.join("clock"), "26").unwrap();
        let answer = mcp.call("relay_next", json!({"card":card})).unwrap();
        assert_eq!(answer["mode_status"], "WAITING_FOR_THINK");
        assert!(answer["text"].is_null() && answer["turn_id"].is_null());
        assert_eq!(reply(&mut mcp, "sai"), Err("STATE".into()));
        assert_eq!(read(&env)["turn"]["text"], "xin chào");
        mcp.close();
    }
}

#[test]
fn the_shared_server_reaches_only_projects_with_a_link() {
    let env = Env::ready(&[]);
    let task = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "x"]).json;
    let token = common::token(&task);
    let mut mcp = Mcp::with(&env, &["mcp", "serve", "--web", "--mock"], "it");
    let ask = |mcp: &mut Mcp, token: &str| mcp.call("project_summary", json!({"task_token": token}));
    assert_eq!(ask(&mut mcp, &token), Err("UNAUTHORIZED".into()), "trusted, but not opened with --web");
    env.ntl(&["cancel"]);
    let linked = common::token(&queued(&env, "auto"));
    assert!(ask(&mut mcp, &linked).is_ok());
    let forged = format!("{}.{}", linked.split_once('.').unwrap().0, "0".repeat(48));
    for bad in [forged.as_str(), "../../x.y", "", "."] {
        assert_eq!(ask(&mut mcp, bad), Err("UNAUTHORIZED".into()), "{bad}");
    }
    mcp.close();
    // The server of one project has neither the card nor its tools.
    let mut mcp = Mcp::start(&env);
    assert_eq!(mcp.call("open_relay", json!({"code": format!("{LINK}.code")})), Err("SCHEMA".into()));
    assert!(mcp.request("resources/read", json!({"uri": "ui://ntl/relay-3.html"}))["error"].is_object());
    mcp.close();
}

/// Stands in for a browser: holds the profile the way Chromium does, and leaves on SIGTERM.
fn fake_browser(env: &Env) -> PathBuf {
    let path = env.dir.join("browser");
    let script = r#"#!/bin/sh
for a in "$@"; do
  case "$a" in --version) echo "Fake 1.0"; exit;; --user-data-dir=*) dir="${a#*=}";; esac
done
env > "$dir/env"
echo "$@" >> "$dir/args"
if [ -L "$dir/SingletonLock" ]; then
  kill -0 "$(readlink "$dir/SingletonLock" | sed 's/.*-//')" 2>/dev/null && exit 0
  rm "$dir/SingletonLock"
fi
ln -s "$(hostname)-$$" "$dir/SingletonLock"
trap 'rm -f "$dir/SingletonLock"; exit 0' TERM
while :; do sleep 0.05; done
"#;
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn setup_opens_one_private_window_and_only_records_what_the_user_said() {
    let env = Env::new();
    let browser = fake_browser(&env);
    let run = |args: &[&str]| {
        let mut c = env.command(args);
        c.env("DISPLAY", ":99")
            .env("OPENAI_API_KEY", "sk-secret-in-the-environment")
            .env("NTL_BROWSER_URL", "http://127.0.0.1:1/");
        c.env("XDG_DATA_HOME", env.dir.join("data"));
        common::parse(c.output().unwrap())
    };
    let browser = browser.to_str().unwrap();
    assert_eq!(run(&["setup", "--account", "free"]).json["error"], "STATE", "nothing was shown yet");
    let first = run(&["setup", "--browser", browser]).json;
    assert_eq!(
        (&first["started"], &first["login"], &first["running"]),
        (&json!(true), &json!("UNKNOWN"), &json!(true)),
        "{first}"
    );
    let profile = PathBuf::from(first["profile"].as_str().unwrap());
    assert_eq!(fs::metadata(&profile).unwrap().permissions().mode() & 0o777, 0o700);
    assert!(!fs::read_to_string(profile.join("env")).unwrap().contains("sk-secret"));
    let args = fs::read_to_string(profile.join("args")).unwrap();
    assert!(!args.contains("--no-sandbox") && !args.contains("remote-debugging"), "{args}");

    let again = run(&["setup"]).json;
    assert_eq!((&again["started"], &again["pid"]), (&json!(false), &first["pid"]), "a second setup joins the window");
    let free = run(&["setup", "--account", "free"]).json;
    assert_eq!((&free["login"], &free["sign_in_survived_reopen"]), (&json!("USER_CONFIRMED"), &json!("UNKNOWN")));
    assert_eq!(run(&["browser", "forget", "--yes"]).json["error"], "STATE", "not under an open window");
    assert_eq!(run(&["browser", "close"]).json["closed"], true);
    assert_eq!(run(&["browser", "close"]).json["closed"], false);

    // A crash leaves the lock behind, naming a process that now belongs to someone else.
    symlink(format!("host-{}", std::process::id()), profile.join("SingletonLock")).unwrap();
    assert_eq!(run(&["browser", "status"]).json["running"], false);
    assert_eq!(run(&["browser", "close"]).json["closed"], false);
    fs::remove_file(profile.join("SingletonLock")).unwrap();

    run(&["browser", "open"]);
    let kept = run(&["setup", "--account", "free", "--custom-mcp", "tunnel"]).json;
    assert_eq!((&kept["sign_in_survived_reopen"], &kept["custom_mcp"]), (&json!("USER_CONFIRMED"), &json!("tunnel")));
    let out = run(&["setup", "--account", "signed-out"]).json;
    assert_eq!(
        (&out["login"], &out["custom_mcp"], &out["sign_in_survived_reopen"]),
        (&json!("LOGIN_REQUIRED"), &Value::Null, &json!("UNKNOWN"))
    );
    run(&["browser", "close"]);
    assert_eq!(run(&["browser", "forget"]).json["error"], "NEEDS_CONFIRM");
    assert!(profile.exists());
    assert_eq!(run(&["browser", "forget", "--yes"]).json["removed"], true);
    assert!(!profile.exists());
}

#[test]
fn no_window_without_a_desktop_or_in_a_directory_that_is_not_ours() {
    let env = Env::new();
    let browser = fake_browser(&env);
    let run = |display: &str| {
        let mut c = env.command(&["setup", "--browser", browser.to_str().unwrap()]);
        c.env("DISPLAY", display).env_remove("WAYLAND_DISPLAY").env("XDG_DATA_HOME", env.dir.join("data"));
        common::parse(c.output().unwrap()).json
    };
    assert_eq!(run("")["error"], "BLOCKED");
    fs::create_dir_all(env.dir.join("data/ntl/browser")).unwrap();
    fs::create_dir(env.dir.join("elsewhere")).unwrap();
    symlink(env.dir.join("elsewhere"), env.dir.join("data/ntl/browser/chatgpt")).unwrap();
    assert_eq!(run(":99")["error"], "POLICY");
    assert_eq!(fs::read_dir(env.dir.join("elsewhere")).unwrap().count(), 0);
}

#[test]
fn a_tunnel_needs_a_terminal_for_its_key_and_a_well_formed_id() {
    let env = Env::new();
    let id = format!("tunnel_{}", "0a".repeat(16));
    let setup = |id: &str, extra: &[&str]| {
        let mut args = vec!["tunnel", "setup", id, "--client", "/bin/true"];
        args.extend(extra);
        let mut c = std::process::Command::new("setsid");
        // Without a controlling terminal there is no /dev/tty, whatever stdin holds.
        let base = env.command(&args);
        c.arg("--wait").arg(base.get_program()).args(base.get_args()).stdin(std::process::Stdio::null());
        for (k, v) in base.get_envs() {
            v.map(|v| c.env(k, v));
        }
        common::parse(c.current_dir(&env.repo).output().unwrap()).json["error"].clone()
    };
    assert_eq!(setup("sk-proj-looks-like-a-key", &[]), "SCHEMA");
    assert_eq!(setup(&id, &["--control-plane", "https://example.com"]), "POLICY");
    assert_eq!(setup(&id, &[]), "BLOCKED");
    assert!(!env.dir.join("config/ntl/tunnel.key").exists());
    assert_eq!(env.ntl(&["tunnel", "start"]).json["error"], "STATE");
    assert_eq!(env.ntl(&["tunnel", "stop"]).json["stopped"], false);
}
