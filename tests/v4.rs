//! Which evidence counts, for how long, and what `ntl open` and `ntl auth` do with a sign-in they cannot vouch for.
//! OpenCode is a shell script here and every credential is made up. The real one: scripts/opencode_test.py.
mod common;
use common::{Env, FIX, Mcp, chain, nonce, token};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

const REAL: &[&str] = &["mcp", "serve"];
const TTL: i64 = 1800;

fn pack(env: &Env) -> Value {
    let out = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]);
    assert_eq!(out.code, 0, "{}", out.json);
    out.json
}

fn live(env: &Env) -> Value {
    env.ntl(&["doctor", "--live"]).json
}

fn proof(live: &Value) -> String {
    format!("{}.{}", live["run"]["run_id"].as_str().unwrap(), live["run"]["evidence"].as_str().unwrap())
}

fn check<'a>(out: &'a Value, id: &str) -> &'a Value {
    out["checks"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("{id} missing: {out}"))
}

/// Moves the clock of every ntl process of this Env, including a server that is already running.
fn shift(env: &Env, seconds: i64) {
    fs::write(env.dir.join("clock"), seconds.to_string()).unwrap();
}

#[test]
fn mixed_tasks_cannot_prove_web_mcp() {
    let env = Env::ready(&["--write", "auto"]);
    let mut mcp = Mcp::with(&env, REAL, "openai-mcp");
    for step in 0..4 {
        let task = pack(&env);
        let t = token(&task);
        mcp.call("ping", json!({"nonce": nonce(&task)})).unwrap();
        match step {
            0 => drop(mcp.call("read_slice", json!({"task_token": t, "path": "calc.py"})).unwrap()),
            1 => {
                let change = json!({"task_token": t, "request_id": "p", "summary": "s", "changes": [env.change("calc.py", FIX)]});
                let patch = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
                mcp.call("apply_approved_patch", json!({"task_token": t, "request_id": "a", "patch_sha256": patch})).unwrap();
            }
            2 => drop(mcp.call("run_named_test", json!({"task_token": t, "request_id": "t", "test_id": "unit"})).unwrap()),
            _ => drop(mcp.call("git_diff", json!({"task_token": t})).unwrap()),
        }
        let seen = live(&env);
        assert_ne!(check(&seen, "D.mcp_run")["result"], "PASS", "{seen}");
        assert_eq!(env.ntl(&["doctor", "--live", "--attest-free", &proof(&seen)]).json["error"], "STATE");
        env.ntl(&["cancel"]);
        assert_eq!(live(&env)["run"]["state"], "INVALID");
    }
    assert_eq!(live(&env)["highest_mode"], "MANUAL");
    mcp.close();
}

#[test]
fn one_whole_run_counts_once_the_user_vouches_for_exactly_that_evidence() {
    let env = Env::ready(&["--write", "auto"]);
    let mut mcp = Mcp::with(&env, REAL, "openai-mcp");
    let task = pack(&env);
    chain(&mut mcp, &env, &task);
    let seen = live(&env);
    assert_eq!((&seen["run"]["state"], &seen["highest_mode"]), (&json!("COMPLETE"), &json!("MANUAL")), "{seen}");
    assert_eq!((&seen["run"]["chatgpt_received"], &seen["run"]["opencode_received"]), (&json!("UNKNOWN"), &json!("UNKNOWN")));
    // The bare flag shows what is missing instead of guessing.
    assert_eq!(env.ntl(&["doctor", "--live", "--attest-free"]).json["error"], "NEEDS_CONFIRM");
    let id = seen["run"]["run_id"].as_str().unwrap();
    assert_eq!(env.ntl(&["doctor", "--live", "--attest-free", &format!("{id}.000000000000")]).json["error"], "STALE");
    let yes = env.ntl(&["doctor", "--live", "--attest-free", &proof(&seen)]).json;
    assert_eq!((&yes["highest_mode"], &yes["run"]["source"]), (&json!("WEB_MCP"), &json!("user_observed")), "{yes}");
    // The user's word is never shown as a passed check.
    assert_eq!(check(&yes, "mcp.free_plan")["result"], "OBSERVED");
    // Evidence that arrives later was not part of what they vouched for.
    mcp.call("read_slice", json!({"task_token": token(&task), "path": "README.md"})).unwrap();
    assert_eq!(live(&env)["highest_mode"], "MANUAL");
    mcp.close();
    // Offline doctor changes nothing and claims nothing.
    let file = env.dir.join("state/ntl/tasks").join(task["task_id"].as_str().unwrap()).join("run.json");
    let before = fs::read(&file).unwrap();
    assert_eq!(env.ntl(&["doctor"]).json["highest_mode"], "MANUAL");
    assert_eq!(fs::read(&file).unwrap(), before);
    let saved = String::from_utf8(before).unwrap();
    assert!(!saved.contains(&nonce(&task)) && !saved.contains(&token(&task)) && !saved.contains("return a"));
}

#[test]
fn a_test_client_stays_a_mock_even_when_attested() {
    let env = Env::ready(&["--write", "auto"]);
    let mut mcp = Mcp::start(&env);
    chain(&mut mcp, &env, &pack(&env));
    let seen = live(&env);
    assert_eq!((&check(&seen, "D.mcp_run")["result"], &seen["run"]["origin"]), (&json!("PASS"), &json!("mock")));
    let out = env.ntl(&["doctor", "--live", "--attest-free", &proof(&seen)]).json;
    assert_eq!((&out["highest_mode"], &out["run"]["origin"]), (&json!("MANUAL"), &json!("mock")));
    assert!(check(&out, "mcp.free_plan")["detail"].as_str().unwrap().starts_with("MOCK"));
    mcp.close();
}

#[test]
fn evidence_and_attestation_end_with_the_run() {
    let env = Env::ready(&["--write", "auto"]);
    shift(&env, 0);
    let mut mcp = Mcp::with(&env, REAL, "openai-mcp");
    chain(&mut mcp, &env, &pack(&env));
    let seen = live(&env);
    let proof = proof(&seen);
    assert_eq!(env.ntl(&["doctor", "--live", "--attest-free", &proof]).json["highest_mode"], "WEB_MCP");
    // Asking again, late, does not add time. Two seconds of slack for the run of this test itself.
    shift(&env, TTL - 60);
    let again = env.ntl(&["doctor", "--live", "--attest-free", &proof]).json;
    assert_eq!((&again["highest_mode"], &again["run"]["expires_at"]), (&json!("WEB_MCP"), &seen["run"]["expires_at"]));
    shift(&env, TTL);
    let old = live(&env);
    assert_eq!((&old["highest_mode"], &old["run"]["state"]), (&json!("MANUAL"), &json!("INVALID")));
    assert_eq!(old["last_success"]["source"], "user_observed", "history stays readable");
    assert_eq!(env.ntl(&["doctor", "--live", "--attest-free", &proof]).json["error"], "EXPIRED");
    // A clock set back does not bring it to life.
    shift(&env, -3600);
    let back = live(&env);
    assert_eq!((&back["highest_mode"], &back["run"]["state"]), (&json!("MANUAL"), &json!("INVALID")));
    mcp.close();
}

#[test]
fn a_nonce_is_refused_late_twice_and_elsewhere() {
    let env = Env::ready(&["--write", "auto"]);
    shift(&env, 0);
    let ping = |mcp: &mut Mcp, n: &str| assert_eq!(mcp.call("ping", json!({"nonce": n})).unwrap()["nonce"], n);
    let step = |id: &str| check(&live(&env), id)["result"].clone();
    let task = pack(&env);

    // Another trusted project's server.
    let other = env.dir.join("other");
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/fixture.sh");
    assert!(std::process::Command::new(script).arg(&other).status().unwrap().success());
    let other = Env { dir: env.dir.clone(), repo: other };
    other.ntl(&["init"]);
    let mut foreign = Mcp::with(&other, REAL, "openai-mcp");
    ping(&mut foreign, &nonce(&task));
    ping(&mut foreign, "bịa");
    foreign.close();
    std::mem::forget(other); // shares `dir` with env
    assert_eq!(step("mcp.ping"), "UNKNOWN");

    let mut mcp = Mcp::with(&env, REAL, "openai-mcp");
    shift(&env, TTL + 1);
    ping(&mut mcp, &nonce(&task));
    shift(&env, 0);
    assert_eq!(step("mcp.ping"), "UNKNOWN");
    ping(&mut mcp, &nonce(&task));
    assert_eq!(step("mcp.ping"), "PASS");

    // A second connection cannot take the run over, and its attempt to continue ends it.
    let mut second = Mcp::with(&env, REAL, "openai-mcp");
    ping(&mut second, &nonce(&task));
    assert_eq!(live(&env)["run"]["state"], "IN_PROGRESS");
    second.call("read_slice", json!({"task_token": token(&task), "path": "calc.py"})).unwrap();
    assert_eq!(live(&env)["run"]["state"], "INVALID");
    second.close();
    mcp.close();
}

#[test]
fn two_servers_racing_for_one_nonce_leave_one_owner() {
    let env = Env::ready(&[]);
    for _ in 0..5 {
        let task = pack(&env);
        let mut racers: Vec<Mcp> = (0..4).map(|n| Mcp::with(&env, REAL, &format!("c{n}"))).collect();
        let n = nonce(&task);
        std::thread::scope(|s| {
            for mcp in &mut racers {
                s.spawn(|| mcp.call("ping", json!({"nonce": n})).unwrap());
            }
        });
        let owner = live(&env)["run"]["client_self_declared"].as_str().unwrap().to_string();
        let index: usize = owner[1..].parse().unwrap();
        racers[index].call("read_slice", json!({"task_token": token(&task), "path": "calc.py"})).unwrap();
        assert_eq!(check(&live(&env), "mcp.tool_read")["result"], "PASS");
        racers.into_iter().for_each(Mcp::close);
        env.ntl(&["cancel"]);
    }
}

#[test]
fn records_of_0_3_and_damaged_ones_have_to_be_verified_again() {
    let env = Env::ready(&["--write", "auto"]);
    fs::create_dir_all(env.dir.join("state/ntl")).unwrap();
    let old = env.dir.join("state/ntl/nonces.json");
    let text = json!({"issued": {}, "confirmed_at": 1, "client": "x", "attested_at": 1}).to_string();
    fs::write(&old, &text).unwrap();
    let out = live(&env);
    assert_eq!((&out["highest_mode"], &out["run"]), (&json!("MANUAL"), &Value::Null));
    assert!(check(&out, "D.mcp_run")["detail"].as_str().unwrap().contains("0.3"));
    assert_eq!(fs::read_to_string(&old).unwrap(), text, "history is kept");

    let mut mcp = Mcp::with(&env, REAL, "openai-mcp");
    let task = pack(&env);
    chain(&mut mcp, &env, &task);
    env.ntl(&["doctor", "--live", "--attest-free", &proof(&live(&env))]);
    let file = env.dir.join("state/ntl/tasks").join(task["task_id"].as_str().unwrap()).join("run.json");
    let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for key in ["expires_at", "last_seen_at", "ping", "account_epoch", "schema_version"] {
        let mut broken = saved.clone();
        broken.as_object_mut().unwrap().remove(key);
        fs::write(&file, broken.to_string()).unwrap();
        assert_eq!(live(&env)["highest_mode"], "MANUAL", "{key}");
    }
    fs::write(&file, saved.to_string()).unwrap();
    assert_eq!(live(&env)["highest_mode"], "WEB_MCP");
    mcp.close();
}

#[test]
fn several_open_runs_need_a_name() {
    let env = Env::ready(&["--write", "auto"]);
    let mut mcp = Mcp::with(&env, REAL, "openai-mcp");
    let first = pack(&env);
    chain(&mut mcp, &env, &first);
    let done = live(&env)["run"].clone();
    // DONE frees the slot, but its run is still open.
    pack(&env);
    let both = live(&env);
    assert_eq!((&both["run"], &both["highest_mode"]), (&Value::Null, &json!("MANUAL")));
    let id = done["run_id"].as_str().unwrap();
    assert!(check(&both, "D.mcp_run")["detail"].as_str().unwrap().contains(id));
    assert_eq!(env.ntl(&["doctor", "--live", "--run", id]).json["run"]["state"], "COMPLETE");
    assert_eq!(check(&env.ntl(&["doctor", "--live", "--run", "nope"]).json, "D.mcp_run")["result"], "UNKNOWN");
    mcp.close();
}

/// A stand-in for the `opencode` command. It answers from files, and leaves `opened` when a session would start.
struct Fake {
    env: Env,
    dir: PathBuf,
}

impl Fake {
    fn new() -> Self {
        let env = Env::new();
        let dir = env.dir.join("fake");
        fs::create_dir(&dir).unwrap();
        let script = r#"#!/bin/sh
echo "$*" >> DIR/calls
store="$XDG_DATA_HOME/auth.json"
case "$1 $2" in
"--version ") cat DIR/version ;;
"models --standalone") cat DIR/models ;;
"auth list")
  case "$(cat DIR/list)" in
  hang) sleep 60 ;;
  fail) echo '[]'; exit 3 ;;
  flood) head -c 3000000 /dev/zero ;;
  *) cat "$store" 2>/dev/null || echo '[]' ;;
  esac ;;
"auth logout")
  grep -c : /proc/net/dev > DIR/interfaces
  [ "$(cat DIR/list)" = stuck ] && exit 1
  python3 - "$store" "$3" "$4" <<'PY'
import json, sys
path, integration, credential = sys.argv[1:]
rows = json.load(open(path))
for row in rows:
    if row["id"] == integration:
        row["connections"] = [c for c in row["connections"] if c.get("id") != credential]
json.dump([r for r in rows if r["connections"]], open(path, "w"))
PY
  ;;
*) echo "$*" > DIR/opened; [ "$2" = "exit7" ] && exit 7; exit 0 ;;
esac
"#;
        fs::write(dir.join("opencode"), script.replace("DIR", dir.to_str().unwrap())).unwrap();
        fs::set_permissions(dir.join("opencode"), fs::Permissions::from_mode(0o755)).unwrap();
        let fake = Self { env, dir };
        fake.set("version", "opencode v2.6.7\n");
        fake.set("models", "");
        fake.set("list", "ok");
        fake
    }

    fn set(&self, name: &str, text: &str) {
        fs::write(self.dir.join(name), text).unwrap();
    }

    fn store(&self, profile: &str) -> PathBuf {
        self.env.dir.join("state/ntl/opencode").join(profile).join("data/auth.json")
    }

    fn sign_in(&self, profile: &str, text: &str) {
        fs::create_dir_all(self.store(profile).parent().unwrap()).unwrap();
        fs::write(self.store(profile), text).unwrap();
    }

    fn command(&self, args: &[&str]) -> std::process::Command {
        let mut c = self.env.command(args);
        c.env("PATH", format!("{}:{}", self.dir.display(), std::env::var("PATH").unwrap()));
        c
    }

    fn run(&self, args: &[&str]) -> (i32, Value, String) {
        let out = self.command(args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        (out.status.code().unwrap_or(-1), serde_json::from_slice(&out.stdout).unwrap_or_default(), text)
    }

    fn opened(&self) -> bool {
        fs::remove_file(self.dir.join("opened")).is_ok()
    }

    fn cost(&self) -> Value {
        self.run(&["cost"]).1
    }
}

const OAUTH: &str = r#"{"type":"credential","id":"cred_oauth","label":"nguoi.dung@example.com","method":"oauth"}"#;
const KEY: &str = r#"{"type":"credential","id":"cred_key","label":"nguoi.dung@example.com","method":"key"}"#;

fn accounts(connections: &str) -> String {
    format!(r#"[{{"id":"openai","name":"OpenAI","connections":[{connections}]}}]"#)
}

const PLAN: &[&str] = &["open", "--chatgpt", "--credits-off", "--", "run", "xin chào"];

#[test]
fn a_sign_in_ntl_cannot_read_never_reaches_a_session() {
    let fake = Fake::new();
    fake.set("models", "openai/m\n");
    fake.sign_in("chatgpt", &accounts(OAUTH));
    assert_eq!((fake.run(PLAN).0, fake.opened()), (0, true), "control: the accepted profile does start");
    let mixed = accounts(&format!("{OAUTH},{KEY}"));
    for bad in [
        "null",
        "{}",
        "[1]",
        "",
        "không phải JSON",
        r#"[{"id":"openai"}]"#,
        r#"[{"id":"openai","connections":null}]"#,
        r#"[{"id":"openai","connections":[{"type":"credential","id":"c"}]}]"#,
        r#"[{"id":"openai","connections":[{"type":"mới","id":"c","method":"oauth"}]}]"#,
        r#"[{"id":"anthropic","connections":[{"type":"credential","id":"c","method":"oauth"}]}]"#,
        r#"{"data":[{"id":"openai","connections":[{"type":"credential","id":"c","method":"key"}]}]}"#,
        "[]",
        &accounts(KEY),
        &mixed,
    ] {
        fake.sign_in("chatgpt", bad);
        let (code, out, text) = fake.run(PLAN);
        assert_eq!((code, &out["error"], fake.opened()), (6, &json!("COST_GUARD_UNVERIFIED"), false), "{bad}: {text}");
        assert!(!text.contains("example.com") && !text.contains("không phải JSON"), "{text}");
    }
    fake.sign_in("chatgpt", &accounts(OAUTH));
    for failure in ["fail", "flood", "hang"] {
        fake.set("list", failure);
        let started = Instant::now();
        let out = fake.command(PLAN).env("NTL_PREFLIGHT_MS", "1500").output().unwrap();
        assert_eq!((out.status.code(), fake.opened()), (Some(6), false), "{failure}");
        assert!(started.elapsed() < Duration::from_secs(15), "{failure}");
    }
    fake.set("list", "ok");
    for version in ["", "opencode v3.0.0", "???"] {
        fake.set("version", version);
        assert_eq!((fake.run(PLAN).0, fake.opened()), (6, false), "{version}");
    }
}

#[test]
fn the_plan_route_needs_the_users_word_about_credits() {
    let fake = Fake::new();
    fake.sign_in("chatgpt", &accounts(OAUTH));
    let (code, out, _) = fake.run(&["open", "--chatgpt"]);
    assert_eq!((code, &out["error"], fake.opened()), (6, &json!("COST_GUARD_UNVERIFIED"), false));
    assert!(out["message"].as_str().unwrap().contains("--credits-off"));
    // Settings that could send `openai` somewhere else.
    let config = fake.env.dir.join("state/ntl/opencode/chatgpt/config/opencode");
    for foreign in ["opencode.json", "plugins/khac.ts"] {
        fs::create_dir_all(config.join("plugins")).unwrap();
        fs::write(config.join(foreign), "{}").unwrap();
        assert_eq!((fake.run(PLAN).0, fake.opened()), (6, false), "{foreign}");
        fs::remove_file(config.join(foreign)).unwrap();
    }
    assert_eq!((fake.run(PLAN).0, fake.opened()), (0, true));
}

#[test]
fn a_refused_profile_can_be_repaired_without_touching_the_others() {
    let fake = Fake::new();
    let normal = fake.env.dir.join("home/.local/share/opencode/auth.json");
    fs::create_dir_all(normal.parent().unwrap()).unwrap();
    for file in [&normal, &fake.store("free")] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, accounts(KEY)).unwrap();
    }
    let both = accounts(&format!("{OAUTH},{KEY}"));
    fake.sign_in("chatgpt", &both);
    assert_eq!(fake.run(PLAN).0, 6);
    let logout = |extra: &[&str]| fake.run(&[&["auth", "logout", "--profile", "chatgpt"], extra].concat());

    let (_, status, text) = fake.run(&["auth", "status"]);
    assert_eq!((&status["state"], status["connections"].as_array().unwrap().len()), (&json!("rejected"), 2));
    assert!(!text.contains("example.com"), "{text}");
    // Two candidates, no answer, or only a look: nothing changes.
    assert_eq!(logout(&["--yes"]).1["error"], "NEEDS_CONFIRM");
    assert_eq!(logout(&["--credential", "cred_key"]).1["error"], "NEEDS_CONFIRM");
    let (code, dry, _) = logout(&["--credential", "cred_key", "--dry-run"]);
    assert_eq!((code, &dry["changed"], &dry["target"]["kind"]), (0, &json!(false), &json!("api_key")));
    fake.set("list", "stuck");
    assert_eq!(logout(&["--credential", "cred_key", "--yes"]).1["error"], "BLOCKED");
    fake.set("list", "ok");
    assert_eq!(fs::read_to_string(fake.store("chatgpt")).unwrap(), both);

    let (code, done, _) = logout(&["--credential", "cred_key", "--yes"]);
    assert_eq!((code, &done["changed"], &done["state"]), (0, &json!(true), &json!("chatgpt_oauth")), "{done}");
    assert_eq!(fs::read_to_string(fake.dir.join("interfaces")).unwrap().trim(), "1", "a key is removed without a network");
    assert_eq!((fake.run(PLAN).0, fake.opened()), (0, true));
    // Again, and once more when nothing is left.
    assert_eq!(logout(&["--credential", "cred_key", "--yes"]).1["changed"], false);
    assert_eq!(logout(&["--yes"]).1["state"], "not_signed_in");
    let (code, last, _) = logout(&["--yes"]);
    assert_eq!((code, &last["changed"]), (0, &json!(false)));
    for file in [&normal, &fake.store("free")] {
        assert_eq!(fs::read_to_string(file).unwrap(), accounts(KEY));
    }
    assert!(!fake.opened(), "repairing never opens a session");

    // A store OpenCode cannot describe is left alone, with a way out.
    fake.sign_in("chatgpt", "hỏng");
    let (code, out, _) = logout(&["--yes"]);
    assert!(code == 6 && out["message"].as_str().unwrap().contains("đổi tên"), "{out}");
    // The old advice now points to the command that works.
    let (_, out, _) = fake.run(&["open", "--chatgpt", "--credits-off", "--", "auth", "logout"]);
    assert!(out["message"].as_str().unwrap().contains("ntl auth logout"), "{out}");
    assert_eq!(fake.run(&["auth", "logout", "--profile", "khac"]).0, 2);
}

#[test]
fn signing_out_ends_open_runs() {
    let fake = Fake::new();
    let env = &fake.env;
    env.ntl(&["init", "--test", "unit=python3 -m unittest discover -s tests -v", "--write", "auto"]);
    let mut mcp = Mcp::with(env, REAL, "openai-mcp");
    chain(&mut mcp, env, &pack(env));
    assert_eq!(live(env)["run"]["state"], "COMPLETE");
    fake.sign_in("chatgpt", &accounts(KEY));
    let (_, out, text) = fake.run(&["auth", "logout", "--profile", "chatgpt", "--yes"]);
    assert_eq!(out["changed"], true, "{text}");
    assert_eq!(live(env)["run"]["state"], "INVALID");
    mcp.close();
}

#[test]
fn cost_reports_the_attempt_that_really_happened_last() {
    let fake = Fake::new();
    assert_eq!(fake.cost()["stage"], "none");
    let (code, ..) = fake.run(&["open", "--", "run", "exit7"]);
    let first = fake.cost();
    assert_eq!((code, &first["stage"], &first["exit_code"]), (7, &json!("exited"), &json!(7)));
    assert_eq!(first["isolation"], "loopback_only");
    // Inferred from isolation, never presented as a count.
    assert_eq!((&first["paid_inference_requests_observed"], &first["requests_blocked"]), (&json!("UNKNOWN"), &json!("UNKNOWN")));

    fake.set("models", "trap/paid\n");
    assert_eq!((fake.run(&["open"]).0, fake.opened()), (6, true), "the marker is from the first launch");
    let second = fake.cost();
    assert_eq!(
        (&second["stage"], &second["isolation"], &second["exit_code"]),
        (&json!("rejected"), &json!("none"), &Value::Null)
    );
    assert!(second["reason"]["message"].as_str().unwrap().contains("trap/paid"));
    assert_eq!(second["earlier"][0]["attempt_id"], first["attempt_id"]);
    let doctor = fake.run(&["doctor"]).1;
    assert_eq!(check(&doctor, "cost_guard")["result"], "BLOCKED");

    fake.set("models", "");
    let mut both: Vec<_> = (0..2)
        .map(|_| fake.command(&["open", "--", "run", "x"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
        .collect();
    both.iter_mut().for_each(|c| assert!(c.wait().unwrap().success()));
    let last = fake.cost();
    assert_eq!((&last["stage"], last["earlier"].as_array().unwrap().len()), (&json!("exited"), 3));
    assert_ne!(last["attempt_id"], last["earlier"][0]["attempt_id"]);
    assert_eq!(last["earlier"][0]["stage"], "exited");
}
