//! V5.2: `ntl go` opens the session that belongs to this project, account and mode, or none. OpenCode is a shell script
//! here and every chat is made up. The real OpenCode: scripts/web_test.py. The real browser: scripts/browser_test.py.
mod common;
use common::{Env, Mcp, Out, parse, sha};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const AGES: i64 = 7 * 24 * 3600 + 60;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn workspace(repo: &Path) -> String {
    sha(fs::canonicalize(repo).unwrap().to_str().unwrap().as_bytes())[..16].into()
}

/// Two trusted projects, both modes confirmed, and an `opencode` that writes down how it was started.
struct Go {
    env: Env,
    other: PathBuf,
}

impl Go {
    fn new() -> Self {
        let env = Env::ready(&[]);
        let other = env.dir.join("other");
        // A clone: OpenCode counts both as one project.
        assert!(Command::new("git").args(["clone", "-q"]).arg(&env.repo).arg(&other).status().unwrap().success());
        let go = Self { env, other };
        assert!(go.command(&go.other, &["init"]).status().unwrap().success());
        let script = r#"#!/bin/sh
case "$1 $2" in
"--version ") echo "opencode v2.7.0" ;;
"models --standalone") printf '%s' "$OPENCODE_CONFIG_CONTENT" | python3 -c 'import json,sys
for m in json.load(sys.stdin)["providers"]["ntl-web"]["models"]: print("ntl-web/" + m)' ;;
"session list") cat DIR/sessions ;;
*) echo "$*" > DIR/opened; echo "$NTL_CONFIRMED $NTL_BEGIN" > DIR/modes; printf '%s' "$OPENCODE_CONFIG_CONTENT" > DIR/config.json; pwd > DIR/cwd ;;
esac
"#;
        let path = go.env.dir.join("opencode");
        fs::write(&path, script.replace("DIR", go.env.dir.to_str().unwrap())).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        // Routing fixtures simulate a session of a previously checked OpenCode, not the compatibility probe.
        let metadata = fs::metadata(&path).unwrap();
        let contract = sha(concat!(
            include_str!("../src/guard/opencode_compat.rs"),
            include_str!("../src/guard.rs"),
            include_str!("../src/web_host.rs"),
            include_str!("../plugin/ntl-web/server.ts"),
            include_str!("../plugin/ntl-web/tui.tsx")
        )
        .as_bytes());
        let cache = go.env.dir.join("state/ntl/opencode-compat");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("candidate.json"), json!({
            "status": "READY", "contract": contract, "probe": {"version": "2.7.0", "server_build": "2.7.0"},
            "binary": {"canonical_path": path.canonicalize().unwrap(), "dev": metadata.dev(), "ino": metadata.ino(), "size": metadata.len(),
                "mtime": [metadata.mtime(), metadata.mtime_nsec()], "ctime": [metadata.ctime(), metadata.ctime_nsec()]},
        }).to_string()).unwrap();
        for repo in [&go.env.repo, &go.other] {
            let file = go.env.dir.join(format!("config/ntl/projects/{}.json", workspace(repo)));
            let mut project: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            project["share_acknowledged"] = json!(true);
            fs::write(file, project.to_string()).unwrap();
        }
        let round = json!({"turn_id": "t", "link_id": "l", "workspace_id": "w", "session": "s", "task_id": "k", "card": "c",
            "conversation": null, "subject": null, "answered_at": now()});
        let proof = |mode: &str| json!({"account_epoch": "", "last": round, "confirmed": {"round": round, "seen": mode, "at": now()}, "task_done_at": null});
        fs::write(
            go.env.dir.join("state/ntl/web-proof.json"),
            json!({"auto": proof("auto"), "think": proof("think")}).to_string(),
        )
        .unwrap();
        fs::create_dir_all(go.env.dir.join("state/ntl/relay")).unwrap();
        go.sessions(&[]);
        go
    }

    fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut c = self.env.command(args);
        c.env("PATH", format!("{}:{}", self.env.dir.display(), std::env::var("PATH").unwrap())).current_dir(dir);
        c
    }

    fn sessions(&self, all: &[(&str, &Path)]) {
        let rows: Vec<Value> =
            all.iter().map(|(id, dir)| json!({"id": id, "title": format!("việc {id}"), "directory": dir})).collect();
        fs::write(self.env.dir.join("sessions"), json!(rows).to_string()).unwrap();
    }

    /// A link whose chat was last heard `silent` seconds ago.
    fn link(&self, id: char, repo: &Path, session: &str, mode: &str, silent: u64, change: Value) {
        let id = id.to_string().repeat(16);
        let dir = self.env.dir.join("state/ntl/relay").join(&id);
        fs::create_dir_all(&dir).unwrap();
        let mut link = json!({"schema_version": 1, "link_id": id, "workspace_id": workspace(repo), "session": session, "mode": mode,
            "created_at": now(), "account_epoch": "", "code_sha256": sha(b"code"), "turn": null,
            "card": {"secret_sha256": sha(b"card"), "mock": false, "seen_at": now() - silent, "conversation": "chat"}});
        link.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        fs::write(dir.join("link.json"), link.to_string()).unwrap();
    }

    /// The arguments OpenCode was started with, or the error code.
    fn go(&self, dir: &Path, args: &[&str]) -> Result<String, (String, String)> {
        let _ = fs::remove_file(self.env.dir.join("opened"));
        let out = self.command(dir, &[&["go", "--no-browser"], args].concat()).output().unwrap();
        match fs::read_to_string(self.env.dir.join("opened")) {
            Ok(args) => Ok(args.trim().into()),
            Err(_) => {
                let Out { json, .. } = parse(out);
                Err((json["error"].as_str().unwrap().into(), json["message"].as_str().unwrap().into()))
            }
        }
    }

    fn code(&self, dir: &Path, args: &[&str]) -> String {
        self.go(dir, args).unwrap_err().0
    }
}

#[test]
fn go_opens_only_the_session_of_this_project_and_mode() {
    let go = Go::new();
    let (repo, other) = (go.env.repo.clone(), go.other.clone());
    assert_eq!(go.go(&repo, &[]).unwrap(), "--standalone", "nothing used yet: a clean session, and /models has both modes");
    go.link('a', &repo, "ses_nha", "auto", 0, json!({}));
    // Heard later than ours, and still none of our business.
    go.link('b', &other, "ses_khac", "auto", 0, json!({}));
    go.link('c', &repo, "ses_gia", "auto", 0, json!({"card": {"secret_sha256": "", "mock": true, "seen_at": now()}}));
    go.link('d', &repo, "ses_chua_ghep", "auto", 0, json!({"card": null}));
    let (r, o): (&Path, &Path) = (&repo, &other);
    go.sessions(&[("ses_khac", o), ("ses_nha", r), ("ses_gia", r), ("ses_chua_ghep", r)]);
    for args in [&["auto"][..], &[], &["--session", "ses_nha"]] {
        assert_eq!(go.go(&repo, args).unwrap(), "--session ses_nha --standalone", "{args:?}");
    }
    assert_eq!(go.go(&other, &["auto"]).unwrap(), "--session ses_khac --standalone");
    assert_eq!(go.go(&repo.join("tests"), &[]).unwrap(), "--session ses_nha --standalone");
    assert_eq!(fs::read_to_string(go.env.dir.join("cwd")).unwrap().trim(), fs::canonicalize(&repo).unwrap().to_str().unwrap());
    for session in ["ses_khac", "ses_gia", "ses_chua_ghep"] {
        assert_eq!(go.code(&repo, &["auto", "--session", session]), "STATE", "{session}");
    }
    // A clean session never carries the old id.
    assert_eq!(go.go(&repo, &["auto", "--new"]).unwrap(), "--standalone");
    assert_eq!(go.go(&repo, &["think"]).unwrap(), "--standalone", "Auto's chat is not Think's");
}

#[test]
fn the_mode_go_begins_with_takes_the_other_one_from_nobody() {
    let go = Go::new();
    let repo = go.env.repo.clone();
    go.link('a', &repo, "ses_nha", "auto", 0, json!({}));
    go.link('b', &repo, "ses_nha", "think", 30, json!({}));
    go.sessions(&[("ses_nha", &repo)]);
    let offered = |args: &[&str]| {
        go.go(&repo, args).unwrap();
        let config: Value = serde_json::from_slice(&fs::read(go.env.dir.join("config.json")).unwrap()).unwrap();
        let models: Vec<String> = config["providers"]["ntl-web"]["models"].as_object().unwrap().keys().cloned().collect();
        let modes = fs::read_to_string(go.env.dir.join("modes")).unwrap();
        (models.join(" "), config["model"].as_str().unwrap().to_string(), modes.trim().to_string())
    };
    let want = |first: &str| ("auto think".into(), format!("ntl-web/{first}"), format!("auto,think ses_nha:{first}"));
    assert_eq!(offered(&["auto"]), want("auto"));
    assert_eq!(offered(&["think"]), want("think"));
    let used = json!({workspace(&repo): {"auto": {"session": "ses_nha", "account_epoch": "", "at": now() - 9},
        "think": {"session": "ses_nha", "account_epoch": "", "at": now()}}});
    fs::write(go.env.dir.join("state/ntl/go.json"), used.to_string()).unwrap();
    assert_eq!(offered(&[]), want("think"), "the last choice here");
    // Visibility does not grant permission to dispatch a turn.
    let proofs = go.env.dir.join("state/ntl/web-proof.json");
    let mut all: Value = serde_json::from_slice(&fs::read(&proofs).unwrap()).unwrap();
    all["think"]["confirmed"] = Value::Null;
    fs::write(&proofs, all.to_string()).unwrap();
    assert_eq!(offered(&["auto"]), ("auto think".into(), "ntl-web/auto".into(), "auto ses_nha:auto".into()));
    assert_eq!(offered(&["think"]), ("auto think".into(), "ntl-web/think".into(), "auto ses_nha:think".into()));
    assert_eq!(offered(&["think", "--trial"]), ("auto think".into(), "ntl-web/think".into(), "auto ses_nha:think".into()));
    fs::write(&proofs, "{}").unwrap();
    fs::remove_file(go.env.dir.join("state/ntl/go.json")).unwrap();
    assert_eq!(offered(&["auto"]), ("auto think".into(), "ntl-web/auto".into(), "ses_nha:auto".into()));
}

#[test]
fn auto_only_ignores_an_old_think_session_and_rejects_explicit_think() {
    let go = Go::new();
    let repo = &go.env.repo;
    go.link('a', repo, "ses_old", "think", 0, json!({}));
    go.sessions(&[("ses_old", repo)]);
    go.env.ntl(&["settings", "think_only", "on"]);
    go.env.ntl(&["settings", "auto_only", "on"]);
    assert_eq!(go.code(repo, &["think", "--trial"]), "POLICY");
    assert_eq!(go.go(repo, &[]).unwrap(), "--standalone");
    let config: Value = serde_json::from_slice(&fs::read(go.env.dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(config["model"], "ntl-web/auto");
    let models = config["providers"]["ntl-web"]["models"].as_object().unwrap();
    assert!(models.len() == 1 && models.contains_key("auto"));
    let report = go.env.ntl(&["modes"]).json;
    assert_eq!(report["modes"].as_array().unwrap().len(), 1);
    assert_eq!(report["modes"][0]["dispatch"], "AUTO_DEFAULT_REQUESTED");
    go.env.ntl(&["settings", "auto_only", "off"]);
    assert_eq!(go.go(repo, &["think"]).unwrap(), "--session ses_old --standalone");
}

#[test]
fn think_only_replaces_remembered_auto_without_opening_or_granting_a_new_project() {
    let go = Go::new();
    go.env.ntl(&["settings", "think_only", "on"]);
    go.env.ntl(&["settings", "hands_free", "on"]);
    go.link('a', &go.env.repo, "ses_auto", "auto", 0, json!({}));
    go.sessions(&[("ses_auto", &go.env.repo)]);
    assert_eq!(go.code(&go.env.repo, &["auto"]), "POLICY");
    let file = go.env.dir.join(format!("config/ntl/projects/{}.json", workspace(&go.other)));
    fs::remove_file(&file).unwrap();
    for repo in [&go.env.repo, &go.other] {
        assert_eq!(go.go(repo, &[]).unwrap(), "--standalone");
        let config: Value = serde_json::from_slice(&fs::read(go.env.dir.join("config.json")).unwrap()).unwrap();
        assert_eq!(config["model"], "ntl-web/think");
        let models = config["providers"]["ntl-web"]["models"].as_object().unwrap();
        assert!(models.len() == 1 && models.contains_key("think"));
    }
    assert!(!file.exists());
    go.env.ntl(&["settings", "think_only", "off"]);
    assert_eq!(go.go(&go.env.repo, &[]).unwrap(), "--session ses_auto --standalone");
}

#[test]
fn pairing_without_a_heartbeat_keeps_its_route_but_has_no_last_seen_label() {
    let go = Go::new();
    let repo = &go.env.repo;
    go.sessions(&[("ses_old", repo)]);
    for (mode, carried) in [("auto", true), ("think", false)] {
        for timestamp in [Value::Null, json!(0), json!(-1), json!(u64::MAX), json!(now() * 1000)] {
            let mut card = json!({"secret_sha256": sha(b"card"), "mock": false});
            if !timestamp.is_null() {
                card["seen_at"] = timestamp;
            }
            go.link('a', repo, "ses_old", mode, 0, json!({"card": card, "begun_by_card": carried}));
            let (code, list) = go.go(repo, &[mode, "--pick"]).unwrap_err();
            assert_eq!(code, "NEEDS_CONFIRM");
            assert!(list.contains("ses_old") && list.contains("(không thấy thẻ)"), "{list}");
        }
    }
}

#[test]
fn several_paired_sessions_are_the_users_choice_until_one_was_used() {
    let go = Go::new();
    let repo = go.env.repo.clone();
    go.link('a', &repo, "ses_mot", "auto", 0, json!({}));
    go.link('b', &repo, "ses_hai", "auto", 500, json!({}));
    go.sessions(&[("ses_mot", &repo), ("ses_hai", &repo)]);
    let (code, list) = go.go(&repo, &["auto"]).unwrap_err();
    assert!(
        code == "NEEDS_CONFIRM" && list.contains("ses_mot") && list.contains("ses_hai") && list.contains("việc ses_hai"),
        "{list}"
    );
    let used = |epoch: &str| {
        let used = json!({workspace(&repo): {"auto": {"session": "ses_hai", "account_epoch": epoch, "at": now()}}});
        fs::write(go.env.dir.join("state/ntl/go.json"), used.to_string()).unwrap();
    };
    used("");
    assert_eq!(go.go(&repo, &[]).unwrap(), "--session ses_hai --standalone", "the one that last brought an answer");
    assert_eq!(go.code(&repo, &["auto", "--pick"]), "NEEDS_CONFIRM");
    used("tài khoản cũ");
    assert_eq!(go.code(&repo, &["auto"]), "NEEDS_CONFIRM", "another account's choice says nothing");
    // OpenCode would make an empty session for an id it no longer knows, and that one would talk into the old chat.
    used("");
    go.sessions(&[("ses_mot", &repo)]);
    assert_eq!(go.go(&repo, &["auto"]).unwrap(), "--session ses_mot --standalone");
    go.sessions(&[("ses_mot", &go.other), ("ses_hai", &go.other)]);
    assert_eq!(go.go(&repo, &["auto"]).unwrap(), "--standalone", "the same ids in a clone of this repository");
}

#[test]
fn an_old_confirmation_is_not_a_lost_card_and_lost_trust_ends_everything() {
    let go = Go::new();
    let repo = go.env.repo.clone();
    go.link('a', &repo, "ses_nha", "think", 500, json!({}));
    go.sessions(&[("ses_nha", &repo)]);
    // Ninety seconds of silence close nothing: the same session opens and waits for its card.
    assert_eq!(go.env.ntl(&["modes"]).json["relay"][0]["card"], "closed");
    assert_eq!(go.go(&repo, &["think"]).unwrap(), "--session ses_nha --standalone");
    fs::write(go.env.dir.join("clock"), AGES.to_string()).unwrap();
    assert_eq!(go.go(&repo, &["think"]).unwrap(), "--session ses_nha --standalone");
    assert!(!fs::read_to_string(go.env.dir.join("modes")).unwrap().contains("auto,think"));
    assert_eq!(
        go.go(&repo, &["think", "--trial"]).unwrap(),
        "--session ses_nha --standalone",
        "confirming again needs no new chat"
    );
    fs::remove_file(go.env.dir.join("clock")).unwrap();
    fs::remove_file(go.env.dir.join(format!("config/ntl/projects/{}.json", workspace(&repo)))).unwrap();
    assert_eq!(go.code(&repo, &["think"]), "NEEDS_CONFIRM", "asks again, as for a new repository");
    assert!(!go.env.dir.join(format!("config/ntl/projects/{}.json", workspace(&repo))).exists());
    assert_eq!(go.env.ntl(&["modes"]).json["workspace_id"], Value::Null);
}

#[test]
fn a_code_opens_one_card_once_and_not_for_long() {
    let env = Env::ready(&[]);
    let go = |code_at: Value| {
        let dir = env.dir.join("state/ntl/relay").join("a".repeat(16));
        fs::create_dir_all(&dir).unwrap();
        let link = json!({"schema_version": 1, "link_id": "a".repeat(16), "workspace_id": workspace(&env.repo), "session": "s", "mode": "auto",
            "created_at": now(), "account_epoch": "", "code_sha256": sha(b"code"), "code_at": code_at, "card": null,
            "turn":{"id":"t","key":"k","state":"QUEUED","text":"x","task_id":"task","deadline":now()+600,"token_sha256":sha(b"turn")}});
        fs::write(dir.join("link.json"), link.to_string()).unwrap();
    };
    let mut mcp = Mcp::with(&env, &["mcp", "serve", "--web", "--mock"], "it");
    let mut open = || mcp.call("open_relay", json!({"code": format!("{}.code", "a".repeat(16))}));
    go(json!(now() - 180));
    assert_eq!(open(), Err("UNAUTHORIZED".into()), "too old");
    go(json!(now()));
    assert!(open().is_ok());
    assert_eq!(open(), Err("UNAUTHORIZED".into()), "used");
    mcp.close();
}

#[test]
fn the_report_says_where_the_patch_is() {
    let env = Env::ready(&["--write", "auto"]);
    let pack = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]).json;
    let mut mcp = Mcp::start(&env);
    common::chain(&mut mcp, &env, &pack);
    mcp.close();
    let report = env.ntl(&["report"]).json;
    assert_eq!(report["patch_in"], "WORKTREE");
    env.git(&["apply", report["patch_file"].as_str().unwrap()]);
    let report = env.ntl(&["report"]).json;
    assert_eq!(
        (&report["patch_in"], &report["merge"], &report["merge_state"]),
        (&json!("MAIN_TREE"), &Value::Null, &json!("CLEAN"))
    );
}
