//! Account profiles and where their tunnel keys rest. Every outside program is a stand-in: a tunnel-client that serves
//! the health socket, a browser that only holds its lock, and a secret-tool that keeps its items in a directory.
mod common;
use common::{Env, Mcp, sha};
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const KEY: &str = "sk-test-runtime-0123456789abcdef";
const LINK: &str = "0123456789abcdef";

fn script(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn command(env: &Env, args: &[&str]) -> Command {
    let secret = env.dir.join("secret-tool");
    if !secret.exists() {
        let (items, seen) = (env.dir.join("keyring"), env.dir.join("secret-argv"));
        fs::create_dir(&items).unwrap();
        script(
            &secret,
            &format!(
                r#"#!/bin/sh
echo "$@" >> '{seen}'
verb="$1"; [ "$verb" = store ] && shift
case "$verb" in
  store) cat > '{items}'/"$5-$7";;
  lookup) cat '{items}'/"$5-$7" 2>/dev/null || exit 1;;
  clear) rm -f '{items}'/"$5-"${{7:-*}};;
esac
"#,
                seen = seen.display(),
                items = items.display()
            ),
        );
        let run = env.dir.join("run");
        fs::create_dir(&run).unwrap();
        fs::set_permissions(&run, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut c = env.command(args);
    for name in ["NTL_PROFILE", "NTL_XDG_CONFIG_HOME", "NTL_XDG_STATE_HOME", "NTL_XDG_CACHE_HOME", "NTL_XDG_DATA_HOME"] {
        c.env_remove(name);
    }
    c.env("NTL_SECRET_TOOL", secret).env("XDG_RUNTIME_DIR", env.dir.join("run")).env("DISPLAY", ":99");
    c
}

/// Runs, and checks on the way that no command ever prints the key.
fn run(env: &Env, args: &[&str]) -> Value {
    let out = command(env, args).output().unwrap();
    let all = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!all.contains(KEY), "{args:?} printed the key: {all}");
    common::parse(out).json
}

fn add(env: &Env, label: &str) -> String {
    run(env, &["profile", "add", label])["id"].as_str().unwrap().to_string()
}

fn profile<'a>(list: &'a Value, id: &str) -> &'a Value {
    list["profiles"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()
}

/// A request of session `ses_a` waiting for its card, as `ntl web-host` leaves it in the default profile.
fn queued(env: &Env) -> Value {
    let task = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "--mode", "auto", "sửa calc.py"]).json;
    let state: Value = serde_json::from_slice(
        &fs::read(env.dir.join(format!("state/ntl/tasks/{}/state.json", task["task_id"].as_str().unwrap()))).unwrap(),
    )
    .unwrap();
    let dir = env.dir.join("state/ntl/relay").join(LINK);
    fs::create_dir_all(&dir).unwrap();
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let epoch = fs::read_to_string(env.dir.join("state/ntl/account-epoch")).unwrap_or_default();
    let link = json!({"schema_version": 1, "link_id": LINK, "workspace_id": state["workspace_id"], "session": "ses_a",
        "mode": "auto", "created_at": at, "code_at": at, "account_epoch": epoch, "code_sha256": sha(b"code"), "card": null,
        "turn": {"id": "t1", "key": "k", "state": "QUEUED", "text": "xin chào", "token_sha256": sha(b"turn"),
            "task_id": task["task_id"], "deadline": at + 600, "answer": null, "answer_sha256": null}});
    fs::write(dir.join("link.json"), link.to_string()).unwrap();
    task
}

fn turn_state(env: &Env) -> String {
    let bytes = fs::read(env.dir.join("state/ntl/relay").join(LINK).join("link.json")).unwrap();
    serde_json::from_slice::<Value>(&bytes).unwrap()["turn"]["state"].as_str().unwrap().to_string()
}

/// Serves what `ntl tunnel start` asks for, and notes which key file it was given and how that file looked.
fn fake_client(env: &Env) -> PathBuf {
    let path = env.dir.join("tunnel-client");
    let seen = env.dir.join("client-saw");
    script(
        &path,
        &format!(
            r#"#!/usr/bin/env python3
import os, socketserver, sys, time
args = sys.argv[1:]
key = args[args.index('--control-plane.api-key') + 1].removeprefix('file:')
with open('{}', 'a') as f:
    f.write('%s %o %s\n' % (key, os.stat(key).st_mode & 0o777, open(key).read()))
class Health(socketserver.StreamRequestHandler):
    def handle(self):
        path = self.rfile.readline().split()[1]
        while self.rfile.readline().strip(): pass
        body = 'ok'
        if path == b'/metrics':
            body = 'http_client_request_duration_seconds_count{{u="/v1/tunnel",http_response_status_code="200"}} 1\n'
            body += 'commands_poll_last_successful_timestamp_seconds %d\n' % time.time()
        self.wfile.write(('HTTP/1.0 200 OK\r\n\r\n' + body).encode())
socketserver.UnixStreamServer(args[args.index('--health.unix-socket') + 1], Health).serve_forever()
"#,
            seen.display()
        ),
    );
    path
}

/// `ntl tunnel setup` in a real pseudo terminal, typing the key at the hidden prompt.
fn tunnel_setup(env: &Env, client: &Path, digit: &str, extra: &[&str]) -> Value {
    let id = format!("tunnel_{}", digit.repeat(32));
    let mut args = vec!["tunnel", "setup", &id, "--client", client.to_str().unwrap()];
    args.extend(extra);
    let base = command(env, &args);
    let quoted: Vec<String> =
        std::iter::once(base.get_program()).chain(base.get_args()).map(|a| format!("'{}'", a.to_str().unwrap())).collect();
    let mut c = Command::new("script");
    c.args(["-qec", &quoted.join(" "), "/dev/null"]).current_dir(&env.repo);
    for (k, v) in base.get_envs() {
        match v {
            Some(v) => c.env(k, v),
            None => c.env_remove(k),
        };
    }
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut said = vec![];
    let mut chunk = [0u8; 1024];
    // Echo is turned off before the prompt's flush, so a key typed earlier would be thrown away.
    while !String::from_utf8_lossy(&said).contains("Enter") {
        let n = out.read(&mut chunk).unwrap();
        assert!(n > 0, "no prompt: {}", String::from_utf8_lossy(&said));
        said.extend_from_slice(&chunk[..n]);
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{KEY}").unwrap();
    out.read_to_end(&mut said).unwrap();
    child.wait().unwrap();
    let said = String::from_utf8_lossy(&said);
    assert!(!said.contains(KEY), "the key was shown: {said}");
    serde_json::from_str(said.lines().rev().find(|l| l.starts_with('{')).unwrap().trim()).unwrap()
}

#[test]
fn two_accounts_do_not_see_each_others_projects_sessions_proofs_or_key() {
    let env = Env::ready(&[]);
    let client = fake_client(&env);
    assert_eq!(tunnel_setup(&env, &client, "a", &[])["saved"], true);
    queued(&env);
    let round = json!({"turn_id": "t0", "link_id": LINK, "workspace_id": "w", "session": "ses_a", "task_id": "k",
        "card": "c", "conversation": null, "subject": null, "answered_at": 1000});
    let epoch = fs::read_to_string(env.dir.join("state/ntl/account-epoch")).unwrap_or_default();
    let proof = json!({"auto": {"account_epoch": epoch, "last": round, "confirmed": null, "task_done_at": null}});
    fs::write(env.dir.join("state/ntl/web-proof.json"), proof.to_string()).unwrap();
    assert_eq!(run(&env, &["modes"])["modes"][0]["real_answer_at"], 1000);

    let other = add(&env, "Công việc");
    assert_eq!(run(&env, &["profile", "add", "công việc"])["error"], "CONFLICT");
    assert_eq!(run(&env, &["profile", "add", "default"])["error"], "SCHEMA");
    assert_eq!(run(&env, &["profile", "add", &"x".repeat(41)])["error"], "SCHEMA");
    // The request of the first account is still under way, so it has to be given up to leave.
    let used = run(&env, &["profile", "use", "Công việc", "--cancel-running"]);
    assert_eq!(used["active"], other.as_str(), "{used}");
    let next: Vec<&str> = used["next"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    let order = ["ntl setup", "ntl tunnel setup", "ntl init", "ntl open --web"];
    assert!(next.len() == 4 && next.iter().zip(order).all(|(s, start)| s.starts_with(start)), "{next:?}");

    assert_eq!(run(&env, &["status"])["error"], "NOT_TRUSTED");
    assert_eq!(run(&env, &["tunnel", "status"])["configured"], false);
    assert_eq!(run(&env, &["tunnel", "start"])["error"], "STATE");
    let modes = run(&env, &["modes"]);
    assert_eq!((&modes["modes"][0]["real_answer_at"], &modes["relay"]), (&Value::Null, &json!([])));
    let list = run(&env, &["profile", "list"]);
    let (first, second) = (profile(&list, "default"), profile(&list, &other));
    assert_eq!((&first["projects"], &first["sessions"], &first["tunnel_configured"]), (&json!(1), &json!(0), &json!(true)));
    assert_eq!((&second["projects"], &second["sessions"], &second["tunnel_configured"]), (&json!(0), &json!(0), &json!(false)));
    assert_eq!((&second["active"], &first["active"], &second["login"]), (&json!(true), &json!(false), &json!("UNKNOWN")));

    // NTL_PROFILE wins over the saved choice, and the answer says so.
    let mut told = command(&env, &["profile", "list"]);
    told.env("NTL_PROFILE", "default");
    let told = common::parse(told.output().unwrap()).json;
    assert_eq!((&told["active"], &told["env_profile"]), (&json!(other), &json!("default")), "{told}");

    assert_eq!(run(&env, &["profile", "rename", "default", "Nhà"])["label"], "Nhà");
    assert_eq!(run(&env, &["profile", "use", "Nhà"])["active"], "default");
    let list = run(&env, &["profile", "list"]);
    assert_eq!((&profile(&list, "default")["projects"], &profile(&list, "default")["label"]), (&json!(1), &json!("Nhà")));
    assert_eq!(run(&env, &["modes"])["modes"][0]["real_answer_at"], Value::Null, "proof must be re-established after returning");
    assert!(env.dir.join("config/ntl/tunnel.key").exists());
}

#[test]
fn leaving_a_busy_profile_takes_an_explicit_cancel_and_a_disabled_one_is_refused() {
    let env = Env::ready(&[]);
    let task = queued(&env);
    let other = add(&env, "B");
    assert_eq!(run(&env, &["profile", "use", "B"])["error"], "BUSY");
    let dry = run(&env, &["profile", "use", "B", "--dry-run", "--cancel-running"]);
    assert_eq!((&dry["active"], &dry["cancelled"]), (&json!("default"), &json!(1)), "{dry}");
    assert_eq!(run(&env, &["profile", "list"])["active"], "default");
    assert_eq!(turn_state(&env), "QUEUED");

    let used = run(&env, &["profile", "use", "B", "--cancel-running"]);
    assert_eq!((&used["active"], &used["cancelled"]), (&json!(other), &json!(1)), "{used}");
    assert_eq!(turn_state(&env), "CANCELLED");
    run(&env, &["profile", "use", "default"]);
    let status = run(&env, &["status", "--task", task["task_id"].as_str().unwrap()]);
    assert_eq!(status["status"], "PAUSED", "cancelled as `ntl cancel` leaves it: {status}");

    assert_eq!(run(&env, &["profile", "disable", "default"])["error"], "STATE", "not the one in use");
    assert_eq!(run(&env, &["profile", "disable", "B"])["disabled"], true);
    assert_eq!(run(&env, &["profile", "use", "B"])["error"], "STATE");
    assert_eq!(run(&env, &["profile", "list"])["active"], "default");
    run(&env, &["profile", "enable", "B"]);
    assert_eq!(run(&env, &["profile", "use", "B"])["active"], other.as_str());
}

#[test]
fn a_late_callback_is_refused_after_switch_even_when_the_original_profile_returns() {
    let env = Env::ready(&[]);
    let task = queued(&env);
    let mut host = Mcp::with(&env, &["mcp", "serve", "--web", "--mock"], "it");
    let open = host.request("tools/call", json!({"name": "open_relay", "arguments": {"code": format!("{LINK}.code")}}));
    let card = open["result"]["_meta"]["ntl/card"].as_str().unwrap();
    let next = host.call("relay_next", json!({"card": card})).unwrap();
    assert_eq!(next["text"], "xin chào");

    let other = add(&env, "B");
    assert_eq!(run(&env, &["profile", "use", "B", "--cancel-running"])["active"], other.as_str());
    let reply = json!({"turn_token": format!("{LINK}.turn"), "text": "MUỘN_A"});
    assert_eq!(host.call("submit_reply", reply.clone()), Err("UNAUTHORIZED".into()));
    assert_eq!(run(&env, &["profile", "use", "default"])["active"], "default");
    assert_eq!(host.call("submit_reply", reply), Err("UNAUTHORIZED".into()));
    assert_eq!(run(&env, &["status", "--task", task["task_id"].as_str().unwrap()])["status"], "PAUSED");
    host.close();
}

#[test]
fn removing_a_profile_is_guarded_and_takes_only_that_profile() {
    let env = Env::ready(&[]);
    let other = add(&env, "B");
    let own = env.dir.join("state/ntl/profiles").join(&other);
    assert_eq!(run(&env, &["profile", "remove", "default", "--yes"])["error"], "POLICY");
    run(&env, &["profile", "use", "B"]);
    assert_eq!(run(&env, &["profile", "remove", "B", "--yes"])["error"], "STATE", "not the one in use");

    let browser = env.dir.join("fake-browser");
    script(
        &browser,
        r#"#!/bin/sh
for a in "$@"; do
  case "$a" in --version) echo "Fake 1.0"; exit;; --user-data-dir=*) dir="${a#*=}";; esac
done
ln -s "$(hostname)-$$" "$dir/SingletonLock"
trap 'rm -f "$dir/SingletonLock"; exit 0' TERM
while :; do sleep 0.05; done
"#,
    );
    assert_eq!(run(&env, &["setup", "--browser", browser.to_str().unwrap()])["running"], true);
    run(&env, &["profile", "use", "default"]);
    let open = run(&env, &["profile", "remove", "B", "--yes"]);
    assert_eq!(open["error"], "STATE", "{open}");
    let mut close = command(&env, &["browser", "close"]);
    close.env("NTL_PROFILE", &other);
    assert_eq!(common::parse(close.output().unwrap()).json["closed"], true);

    let asked = run(&env, &["profile", "remove", "B"]);
    assert_eq!(asked["error"], "NEEDS_CONFIRM");
    assert!(asked["message"].as_str().unwrap().contains(&other) && own.exists(), "{asked}");
    assert_eq!(run(&env, &["profile", "remove", "B", "--yes"])["removed"], true);
    assert!(!own.exists() && !env.dir.join("data/ntl/profiles").join(&other).exists());
    assert_eq!(run(&env, &["profile", "list"])["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(run(&env, &["status", "--task", "nope"])["error"], "STATE", "the default project is still trusted");
}

#[test]
fn tunnels_and_their_keys_stay_with_their_profile() {
    let env = Env::new();
    fs::set_permissions(&env.dir, fs::Permissions::from_mode(0o700)).unwrap();
    let client = fake_client(&env);
    let saw = || fs::read_to_string(env.dir.join("client-saw")).unwrap();
    let running = |id: &str| profile(&run(&env, &["profile", "list"]), id)["tunnel_running"].clone();

    // The default stays a private file, and ntl will not use one somebody else could have touched.
    assert_eq!(tunnel_setup(&env, &client, "a", &[])["key_store"], "file");
    let key = env.dir.join("config/ntl/tunnel.key");
    assert_eq!(fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    fs::set_permissions(&key, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(run(&env, &["tunnel", "start"])["error"], "POLICY");
    fs::rename(&key, env.dir.join("moved")).unwrap();
    fs::set_permissions(env.dir.join("moved"), fs::Permissions::from_mode(0o600)).unwrap();
    symlink(env.dir.join("moved"), &key).unwrap();
    assert_eq!(run(&env, &["tunnel", "start"])["error"], "POLICY");
    assert!(!env.dir.join("client-saw").exists(), "the client was never started");
    fs::rename(env.dir.join("moved"), &key).unwrap();
    assert_eq!(run(&env, &["tunnel", "start"])["ready"], true);
    let removed = run(&env, &["uninstall"]);
    assert_eq!(removed["status"], "REMOVED", "{removed}");
    assert_eq!(running("default"), true, "gỡ thường phải giữ tunnel mượn");

    let other = add(&env, "B");
    let used = run(&env, &["profile", "use", "B", "--keep-tunnel"]);
    assert_eq!((&used["tunnel_stopped"], running("default")), (&json!(false), json!(true)));
    run(&env, &["profile", "use", "default"]);
    let used = run(&env, &["profile", "use", "B"]);
    assert_eq!((&used["tunnel_stopped"], running("default")), (&json!(true), json!(false)));

    // In the keyring: nothing on disk between starts, nothing on a command line.
    let saved = tunnel_setup(&env, &client, "b", &["--store", "keyring"]);
    assert_eq!(saved["key_store"], "keyring", "{saved}");
    let own = env.dir.join("config/ntl/profiles").join(&other);
    assert!(!own.join("tunnel.key").exists());
    let item = env.dir.join(format!("keyring/{other}-tunnel_{}", "b".repeat(32)));
    assert_eq!(fs::read_to_string(&item).unwrap(), KEY);
    assert!(!fs::read_to_string(env.dir.join("secret-argv")).unwrap().contains(KEY));
    let started = run(&env, &["tunnel", "start"]);
    assert_eq!((&started["ready"], &started["key_store"]), (&json!(true), &json!("keyring")), "{started}");
    let last = saw().lines().last().unwrap().to_string();
    let used_file = PathBuf::from(last.split(' ').next().unwrap());
    assert!(used_file.starts_with(env.dir.join("run")) && last.ends_with(&format!(" 600 {KEY}")), "{last}");
    assert!(!used_file.exists(), "removed once the client had read it");

    // Uninstalling with --purge stops every tunnel and empties the keyring, whichever profile is active.
    run(&env, &["profile", "use", "default", "--keep-tunnel"]);
    assert_eq!(run(&env, &["tunnel", "start"])["ready"], true);
    let gone = run(&env, &["uninstall", "--purge"]);
    assert_eq!(gone["status"], "REMOVED", "{gone}");
    let listed: Vec<(&str, bool)> = gone["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["tunnel_running"].as_bool().unwrap()))
        .collect();
    assert_eq!(listed, [("default", true), (other.as_str(), true)], "{gone}");
    assert!(!item.exists() && !env.dir.join("state/ntl").exists() && !env.dir.join("config/ntl").exists());
}

#[test]
fn migrating_from_one_account_moves_nothing_and_backs_up_once() {
    let env = Env::ready(&[]);
    let config = env.dir.join("config/ntl");
    fs::write(config.join("tunnel.json"), json!({"tunnel_id": "t", "client": "/bin/true", "client_sha256": "0"}).to_string())
        .unwrap();
    fs::write(config.join("tunnel.key"), KEY).unwrap();
    let backups = env.dir.join("state/ntl/backup");

    let dry = run(&env, &["profile", "migrate", "--dry-run"]);
    assert_eq!((&dry["registry"], &dry["backup_files"], &dry["projects"]), (&json!("would_create"), &json!(2), &json!(1)));
    assert!(!backups.exists() && !config.join("profiles.json").exists());

    let done = run(&env, &["profile", "migrate"]);
    assert_eq!(
        (&done["registry"], &done["tunnel_configured"], &done["key_store"]),
        (&json!("created"), &json!(true), &json!("file"))
    );
    let backup = PathBuf::from(done["backup"].as_str().unwrap());
    assert!(backup.join("tunnel.json").exists() && !backup.join("tunnel.key").exists());
    assert_eq!(fs::read_dir(backup.join("projects")).unwrap().count(), 1);
    assert!(config.join("tunnel.key").exists() && config.join("projects").exists(), "nothing moved");

    let again = run(&env, &["profile", "migrate"]);
    assert_eq!((&again["registry"], &again["backup"]), (&json!("exists"), &done["backup"]));
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);

    // A damaged registry is refused, not replaced: writing over it would orphan the other profiles.
    fs::write(config.join("profiles.json"), "{").unwrap();
    assert_eq!(run(&env, &["profile", "add", "B"])["error"], "CONFIG");
    assert_eq!(fs::read_to_string(config.join("profiles.json")).unwrap(), "{");
}
