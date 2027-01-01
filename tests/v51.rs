//! V5.1: what the user confirmed about a mode, what the chat did with a request, cancelling, and two sessions in one
//! project. The client here is a fixture, whatever name it carries.
mod common;
use common::{Env, FIX, Mcp, sha};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WEB: &[&str] = &["mcp", "serve", "--web"];
const MOCK: &[&str] = &["mcp", "serve", "--web", "--mock"];

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn rpc(env: &Env, session: &str, operation: &str, payload: Value) -> Value {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let id = format!("q{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let mut body = json!({"directory": env.repo});
    body.as_object_mut().unwrap().extend(payload.as_object().unwrap().clone());
    let message = json!({"protocol_version": 1, "request_id": id, "session_id": session, "workspace_id": null,
        "operation": operation, "payload": body, "deadline": 9_999_999_999u64});
    let mut child = env.command(&["rpc"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(message.to_string().as_bytes()).unwrap();
    let out = common::parse(child.wait_with_output().unwrap()).json;
    if out["ok"] == true { out["result"].clone() } else { out["error"]["code"].clone() }
}

/// A session's MCP task and its link, as `ntl web-host` leaves them after a request.
struct Relay {
    dir: PathBuf,
    id: String,
    pack: Value,
}

impl Relay {
    fn new(env: &Env, id: char, session: &str, mode: &str) -> Self {
        let pack = rpc(env, session, "pack", json!({"text": "sửa calc.py", "yes": true, "web_mcp": true, "mode": mode}));
        let id = id.to_string().repeat(16);
        let relay = Self { dir: env.dir.join("state/ntl/relay").join(&id), id, pack };
        fs::create_dir_all(&relay.dir).unwrap();
        let state = env.dir.join(format!("state/ntl/tasks/{}/state.json", relay.pack["task_id"].as_str().unwrap()));
        let state: Value = serde_json::from_slice(&fs::read(state).unwrap()).unwrap();
        let epoch = fs::read_to_string(env.dir.join("state/ntl/account-epoch")).unwrap_or_default();
        relay.write(&json!({"schema_version": 1, "link_id": relay.id, "workspace_id": state["workspace_id"], "session": session,
            "mode": mode, "created_at": now(), "code_at": now(), "account_epoch": epoch, "code_sha256": sha(b"code"), "card": null, "turn": relay.turn("turn")}));
        relay
    }

    fn turn(&self, token: &str) -> Value {
        json!({"id": format!("id-{token}"), "key": "k", "state": "QUEUED", "text": "xin chào", "token_sha256": sha(token.as_bytes()),
            "task_id": self.pack["task_id"], "deadline": now() + 30 * 24 * 3600, "answer": null, "answer_sha256": null})
    }

    fn write(&self, link: &Value) {
        fs::write(self.dir.join("link.json"), link.to_string()).unwrap();
    }

    fn read(&self) -> Value {
        serde_json::from_slice(&fs::read(self.dir.join("link.json")).unwrap()).unwrap()
    }

    fn state(&self) -> Value {
        self.read()["turn"]["state"].clone()
    }

    fn open(&self, mcp: &mut Mcp, meta: Value) -> Result<String, String> {
        let call = json!({"name": "open_relay", "arguments": {"code": format!("{}.code", self.id)}, "_meta": meta});
        let result = mcp.request("tools/call", call)["result"].clone();
        match result["_meta"]["ntl/card"].as_str() {
            Some(card) => Ok(card.into()),
            None => Err(result["structuredContent"]["error"].as_str().unwrap().into()),
        }
    }

    fn reply(&self, mcp: &mut Mcp, token: &str, text: &str, meta: Value) -> Result<Value, String> {
        let arguments = json!({"turn_token": format!("{}.{token}", self.id), "text": text});
        let result =
            mcp.request("tools/call", json!({"name": "submit_reply", "arguments": arguments, "_meta": meta}))["result"].clone();
        let body = result["structuredContent"].clone();
        if result["isError"] == true { Err(body["error"].as_str().unwrap().into()) } else { Ok(body) }
    }
}

fn next(mcp: &mut Mcp, card: &str) -> Value {
    mcp.call("relay_next", json!({"card": card})).unwrap()
}

fn report(mcp: &mut Mcp, card: &str, turn: &str, outcome: &str) -> bool {
    mcp.call("relay_sent", json!({"card": card, "turn_id": turn, "outcome": outcome})).unwrap()["open"].as_bool().unwrap()
}

fn mode(env: &Env, index: usize) -> Value {
    env.ntl(&["modes"]).json["modes"][index].clone()
}

/// One turn there and back from a client that is not marked as a test, so it counts like a real one.
fn round(env: &Env, id: char, mode: &str, meta: Value) {
    let relay = Relay::new(env, id, &format!("ses_{id}"), mode);
    let mut mcp = Mcp::with(env, WEB, "it");
    let clock = env.dir.join("clock");
    let ahead = fs::read_to_string(&clock).map_or(0, |s| s.trim().parse::<i64>().unwrap());
    let mut link = relay.read();
    link["code_at"] = json!(now().saturating_add_signed(ahead));
    relay.write(&link);
    let card = relay.open(&mut mcp, meta.clone()).unwrap();
    // The first request waits until ChatGPT has finished writing about the card.
    fs::write(clock, (ahead + 26).to_string()).unwrap();
    next(&mut mcp, &card);
    relay.reply(&mut mcp, "turn", "x", meta).unwrap();
    mcp.close();
}

#[test]
fn a_confirmation_belongs_to_one_turn_and_does_not_outlive_it() {
    let env = Env::ready(&[]);
    round(&env, 'a', "auto", json!({}));
    assert_eq!(env.ntl(&["modes", "--trial", "auto", "--saw", "auto"]).json["modes"][0]["mode_evidence"], "MODE_USER_CONFIRMED");
    let clock = |seconds: i64| fs::write(env.dir.join("clock"), seconds.to_string()).unwrap();
    // A later turn must not lend its age to the older confirmation.
    clock(6 * 24 * 3600);
    round(&env, 'b', "auto", json!({}));
    assert_eq!(mode(&env, 0)["in_models"], true);
    clock(7 * 24 * 3600 + 60);
    let expired = mode(&env, 0);
    assert_eq!((&expired["in_models"], &expired["mode_evidence"]), (&json!(false), &json!("MODE_UNVERIFIED")));
    assert_eq!(env.ntl(&["open", "--web", "--no-browser", "--yes"]).json["error"], "MODE_UNVERIFIED");
    assert_eq!(
        env.ntl(&["modes", "--trial", "auto", "--saw", "auto"]).json["error"],
        "STATE",
        "that turn is too old to vouch for"
    );
    clock(-3600);
    assert_eq!(mode(&env, 0)["in_models"], false, "a clock that went back proves nothing");
}

#[test]
fn another_account_starts_from_nothing_however_ntl_learns_of_it() {
    let env = Env::ready(&[]);
    let who = |name: &str| json!({"openai/subject": name, "openai/session": format!("chat of {name}")});
    let confirm = |mode: &str| env.ntl(&["modes", "--trial", mode, "--saw", mode]).json;
    round(&env, 'a', "auto", who("một"));
    confirm("auto");
    assert_eq!(mode(&env, 0)["in_models"], true);
    // The site names another user, though nobody told ntl.
    round(&env, 'b', "auto", who("hai"));
    assert_eq!(mode(&env, 0)["in_models"], false);
    confirm("auto");
    assert_eq!(mode(&env, 0)["in_models"], true);
    let kept = fs::read_to_string(env.dir.join("state/ntl/web-proof.json")).unwrap();
    assert!(!kept.contains("hai"), "ids are kept as hashes only: {kept}");
    // Deleting the browser's sign-in ends it as well.
    assert_eq!(env.ntl(&["browser", "forget", "--yes"]).json["removed"], false);
    assert_eq!(mode(&env, 0)["in_models"], false);
}

#[test]
fn an_answer_counts_only_from_the_chat_that_has_the_card() {
    let env = Env::ready(&[]);
    let (a, b) = (Relay::new(&env, 'a', "ses_a", "auto"), Relay::new(&env, 'b', "ses_a2", "think"));
    let mut mcp = Mcp::with(&env, MOCK, "it");
    let chat = |name: &str| json!({"openai/session": name});
    let card = a.open(&mut mcp, chat("một")).unwrap();
    assert_eq!(b.open(&mut mcp, chat("một")), Err("BUSY".into()), "one chat never serves two sessions or modes");
    next(&mut mcp, &card);
    assert_eq!(a.reply(&mut mcp, "turn", "x", chat("hai")), Err("UNAUTHORIZED".into()));
    assert!(a.reply(&mut mcp, "turn", "x", chat("một")).is_ok());
    assert!(b.open(&mut mcp, chat("hai")).is_ok());
    mcp.close();
}

#[test]
fn what_the_chat_did_with_a_request_is_never_guessed() {
    let env = Env::ready(&[]);
    let relay = Relay::new(&env, 'a', "ses_a", "think");
    let mut mcp = Mcp::with(&env, MOCK, "it");
    let card = relay.open(&mut mcp, json!({})).unwrap();
    assert_eq!(next(&mut mcp, &card)["text"], "xin chào");
    // Refused: nothing was posted. A card loaded again offers the button, and only a click hands the request on.
    assert!(report(&mut mcp, &card, "id-turn", "refused"));
    let again = next(&mut mcp, &card);
    assert_eq!((&again["text"], &again["click"]), (&Value::Null, &json!(true)));
    assert!(report(&mut mcp, &card, "id-turn", "clicked"));
    assert!(!report(&mut mcp, &card, "id-turn", "clicked"), "a second button for the same turn posts nothing");
    assert!(!report(&mut mcp, &card, "id-turn", "unknown"));
    assert!(report(&mut mcp, &card, "id-turn/2", "unknown"));
    assert_eq!((relay.state(), relay.read()["turn"]["text"].clone()), (json!("DELIVERY_UNKNOWN"), Value::Null));
    assert_eq!(next(&mut mcp, &card), json!({"turn_id": null, "busy": true}));
    // Taking a message is not yet working on it.
    assert!(report(&mut mcp, &card, "id-turn/2", "accepted"));
    assert_eq!(relay.state(), "SENT");
    mcp.call("project_summary", json!({"task_token": common::token(&relay.pack)})).unwrap();
    assert_eq!(relay.state(), "STARTED");
    let shown = env.ntl(&["modes"]).json["relay"][0].clone();
    assert_eq!((&shown["last_turn"]["clicks"], &shown["mock"]), (&json!(1), &json!(true)));
    assert!(!shown.to_string().contains("xin chào"));
    mcp.close();
}

#[test]
fn a_request_lost_on_its_way_goes_again_only_to_the_page_that_missed_it() {
    let env = Env::ready(&[]);
    let relay = Relay::new(&env, 'a', "ses_a", "auto");
    let mut mcp = Mcp::with(&env, MOCK, "it");
    let card = relay.open(&mut mcp, json!({})).unwrap();
    let mut ask = |view: &str, got: &str| mcp.call("relay_next", json!({"card": card, "view": view, "got": got})).unwrap();
    assert_eq!(ask("v1", "")["turn_id"], "id-turn");
    // The machine slept before that answer arrived. The same page asks again and says so.
    assert_eq!(ask("v1", "")["text"], "xin chào");
    assert_eq!(relay.state(), "DELIVERED");
    // Once it had the request, or on any other page, nobody can tell what became of it.
    assert_eq!(ask("v1", "id-turn"), json!({"turn_id": null, "busy": true}));
    assert_eq!(relay.state(), "DELIVERY_UNKNOWN");
    assert_eq!(ask("v1", ""), json!({"turn_id": null, "busy": true}));
    let mut link = relay.read();
    link["turn"] = relay.turn("two");
    relay.write(&link);
    assert_eq!(ask("v1", "id-turn")["turn_id"], "id-two");
    assert_eq!(ask("v2", ""), json!({"turn_id": null, "busy": true}));
    assert_eq!(relay.state(), "DELIVERY_UNKNOWN");
    mcp.close();
}

#[test]
fn a_chat_that_may_still_be_writing_gets_nothing_new() {
    let env = Env::ready(&[]);
    let relay = Relay::new(&env, 'a', "ses_a", "auto");
    let mut mcp = Mcp::with(&env, MOCK, "it");
    let card = relay.open(&mut mcp, json!({})).unwrap();
    next(&mut mcp, &card);
    report(&mut mcp, &card, "id-turn", "accepted");
    // The OpenCode that asked died without a word: its lock is free, and the next poll ends the turn and the task.
    fs::write(relay.dir.join("host.lock"), "").unwrap();
    assert_eq!(next(&mut mcp, &card)["stopped"], "id-turn");
    assert_eq!((relay.state(), rpc(&env, "ses_a", "status", json!({}))["status"].clone()), (json!("CANCELLED"), json!("PAUSED")));
    assert_eq!(env.ntl(&["modes"]).json["relay"][0]["remote"], "REMOTE_CANCEL_UNKNOWN");
    let token = json!({"task_token": common::token(&relay.pack)});
    assert_eq!(mcp.call("project_summary", token), Err("UNAUTHORIZED".into()));

    let mut link = relay.read();
    fs::remove_file(relay.dir.join("host.lock")).unwrap();
    link["turn"] = relay.turn("two");
    relay.write(&link);
    assert_eq!(next(&mut mcp, &card)["stopped"], "id-turn", "the new request waits");
    assert_eq!(relay.state(), "QUEUED");
    // The late answer is refused, and shows that ChatGPT is done with it.
    assert_eq!(relay.reply(&mut mcp, "turn", "muộn", json!({})), Err("STALE".into()));
    assert_eq!(next(&mut mcp, &card)["turn_id"], "id-two");

    // The user's own word frees the chat too.
    link["turn"] = relay.turn("three");
    relay.write(&link);
    assert!(!report(&mut mcp, &card, "id-other", "stopped"));
    assert!(report(&mut mcp, &card, "id-turn", "stopped"));
    assert_eq!(next(&mut mcp, &card)["turn_id"], "id-three");

    // Nobody has to say so for ever: a chat that still writes would refuse the next message by itself.
    let clock = |s: &str| fs::write(env.dir.join("clock"), s).unwrap();
    link["turn"] = relay.turn("four");
    relay.write(&link);
    clock("280");
    assert_eq!(next(&mut mcp, &card)["stopped"], "id-turn");
    clock("310");
    assert_eq!(next(&mut mcp, &card)["turn_id"], "id-four");
    mcp.close();
}

fn running(needle: &str) -> bool {
    fs::read_dir("/proc").unwrap().flatten().any(|e| {
        fs::read(e.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&format!("sleep\0{needle}")))
    })
}

fn until(what: &str, check: impl Fn() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn two_sessions_of_one_project_work_side_by_side() {
    let env = Env::ready(&["--write", "auto"]);
    let mark = format!("6{:05}", std::process::id() % 100_000);
    env.ntl(&["init", "--test", &format!("slow=sleep {mark}")]);
    let pack = |session: &str| rpc(&env, session, "pack", json!({"text": "sửa calc.py", "yes": true, "web_mcp": true}));
    let (a, b) = (pack("ses_a"), pack("ses_b"));
    assert_ne!(a["task_id"], b["task_id"]);
    assert_eq!(pack("ses_a"), "BUSY", "one job per session");
    assert_eq!(env.ntl(&["status"]).json["error"], "NEEDS_CONFIRM", "the command line has to name one of them");

    let (ta, tb) = (common::token(&a), common::token(&b));
    let slow = {
        let mut mcp = Mcp::with(&env, &["mcp", "serve", "--mock"], "a");
        let call = json!({"task_token": ta, "request_id": "s", "test_id": "slow"});
        std::thread::spawn(move || mcp.call("run_named_test", call))
    };
    until("A's test runs", || running(&mark));
    // B reads, writes and tests meanwhile.
    let mut mcp = Mcp::with(&env, &["mcp", "serve", "--mock"], "b");
    common::chain(&mut mcp, &env, &b);
    assert!(running(&mark), "B did not disturb A's test");
    assert_eq!(rpc(&env, "ses_a", "cancel", json!({}))["cancel"], "done");
    assert!(!running(&mark));
    assert_eq!(slow.join().unwrap().unwrap()["outcome"], "cancelled");
    assert!(mcp.call("git_diff", json!({"task_token": tb})).unwrap()["diff"].as_str().unwrap().contains("return a + b"));
    assert_eq!(mcp.call("git_diff", json!({"task_token": ta})), Err("UNAUTHORIZED".into()));
    mcp.close();
    assert_eq!(rpc(&env, "ses_b", "report", json!({}))["merge_state"], "CLEAN");
}

#[test]
fn the_same_file_changed_twice_is_a_conflict_and_nothing_is_merged() {
    let env = Env::ready(&["--write", "auto"]);
    let packs = ["ses_a", "ses_b"].map(|s| rpc(&env, s, "pack", json!({"text": "sửa calc.py", "yes": true, "web_mcp": true})));
    for pack in &packs {
        let mut mcp = Mcp::with(&env, &["mcp", "serve", "--mock"], "it");
        common::chain(&mut mcp, &env, pack);
        mcp.close();
    }
    for session in ["ses_a", "ses_b"] {
        let report = rpc(&env, session, "report", json!({}));
        assert_eq!((&report["merge_state"], &report["merge"]), (&json!("CONFLICT"), &Value::Null), "{report}");
        assert_eq!(report["conflicts"][0]["path"], "calc.py");
    }
    assert_eq!(env.git(&["status", "--porcelain"]), "");

    // The user's own later edit of the file counts the same way.
    let env = Env::ready(&["--write", "auto"]);
    let pack = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]).json;
    let mut mcp = Mcp::start(&env);
    common::chain(&mut mcp, &env, &pack);
    mcp.close();
    assert_eq!(env.ntl(&["report"]).json["merge_state"], "CLEAN");
    fs::write(env.repo.join("calc.py"), "khác\n").unwrap();
    assert_eq!(env.ntl(&["report"]).json["merge_state"], "CONFLICT");
}

#[test]
fn a_cancellation_that_met_a_write_is_carried_out_by_whoever_comes_next() {
    let env = Env::ready(&["--write", "auto"]);
    let pack = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]).json;
    let token = common::token(&pack);
    let mut mcp = Mcp::start(&env);
    let change = json!({"task_token": token, "request_id": "p", "summary": "s", "changes": [env.change("calc.py", FIX)]});
    let patch = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
    // The process that asked for it died right after raising the flag.
    let dir = env.dir.join(format!("state/ntl/tasks/{}", pack["task_id"].as_str().unwrap()));
    fs::write(dir.join("cancel"), "").unwrap();
    let apply = json!({"task_token": token, "request_id": "a", "patch_sha256": patch});
    assert_eq!(mcp.call("apply_approved_patch", apply), Err("UNAUTHORIZED".into()));
    assert_eq!(env.ntl(&["report"]).json["diff"], "");
    assert_eq!(env.ntl(&["cancel"]).json["cancel"], "done");
    assert_eq!(env.ntl(&["status"]).json["status"], "PAUSED");
    assert!(!dir.join("cancel").exists());
    mcp.close();
}

#[test]
fn a_project_without_trust_gives_nothing_back() {
    let env = Env::ready(&[]);
    let mark = format!("7{:05}", std::process::id() % 100_000);
    env.ntl(&["init", "--test", &format!("slow=sleep {mark}"), "--timeout", "2"]);
    let token = common::token(&env.ntl(&["pack", "--yes", "--channel", "web-mcp", "x"]).json);
    let mut mcp = Mcp::start(&env);
    let record = fs::read_dir(env.dir.join("config/ntl/projects")).unwrap().next().unwrap().unwrap().path();
    let call = json!({"task_token": token, "request_id": "s", "test_id": "slow"});
    let test = std::thread::spawn(move || (mcp.call("run_named_test", call), mcp));
    until("the test runs", || running(&mark));
    fs::remove_file(record).unwrap();
    let (late, mut mcp) = test.join().unwrap();
    assert!(late.is_err(), "a result that arrives after the trust is gone is withheld: {late:?}");
    assert!(mcp.call("project_summary", json!({"task_token": token})).is_err());
    mcp.kill();
}
