//! Follow-ups, modes, token limits, cancellation and the raw MCP wire. No ChatGPT and no network.
mod common;
use common::{Env, FIX, Mcp, token};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn done(env: &Env) -> Value {
    let task = env.pack();
    assert_eq!(env.apply(&env.response(&task, json!([env.change("calc.py", FIX)]))).json["status"], "DONE");
    task
}

fn packet(result: &Value) -> String {
    fs::read_to_string(result["packet"].as_str().unwrap()).unwrap()
}

#[test]
fn a_follow_up_answers_from_evidence_and_can_change_code_again() {
    let env = Env::ready(&[]);
    let task = done(&env);
    let asked = env.ntl(&["follow", "Bạn vừa thay dòng nào?"]).json;
    assert_eq!((&asked["generation"], &asked["status"]), (&json!(3), &json!("WAITING_USER")), "{asked}");
    let text = packet(&asked);
    // Earlier request, changed line and the real result are there; the unchanged test file is only named.
    assert!(text.contains("Yêu cầu 1: sửa calc.py") && text.contains("calc.py dòng 6") && text.contains("Passed"), "{text}");
    assert!(text.contains("path=tests/test_calc.py") && !text.contains("class AddTest"), "{text}");

    let mut answer = env.response(&task, json!([]));
    answer["generation"] = json!(3);
    answer["summary"] = json!("Dòng 6 của calc.py");
    let got = env.apply(&answer).json;
    assert_eq!((&got["answered"], &got["status"], &got["answer"]), (&json!(true), &json!("DONE"), &json!("Dòng 6 của calc.py")));
    assert_eq!(got["changed_lines"], json!([{"path": "calc.py", "lines": ["6"]}]));
    assert_eq!(got["tests"][0]["outcome"], "passed");
    assert_eq!(env.apply(&answer).json["replayed"], true);

    // Third turn changes code, in a chat that has not seen the files.
    let third = env.ntl(&["follow", "--full", "Thêm chú thích"]).json;
    assert!(packet(&third).contains("class AddTest"));
    let current = fs::read(env.worktree().join("calc.py")).unwrap();
    let mut edit = env.response(
        &task,
        json!([{"path": "calc.py", "old_sha256": common::sha(&current),
        "diff": "@@ -5,2 +5,3 @@\n     \"\"\"Trả về a + b.\"\"\"\n+    # đúng với cả số âm\n     return a + b\n"}]),
    );
    edit["generation"] = third["generation"].clone();
    assert_eq!(env.apply(&edit).json["status"], "DONE");
    let report = env.ntl(&["report"]).json;
    assert_eq!(report["changed_lines"], json!([{"path": "calc.py", "lines": ["6-7"]}]));
    assert_eq!(report["turns"].as_array().unwrap().len(), 3);
}

#[test]
fn an_answer_without_changes_is_only_valid_for_a_follow_up() {
    let env = Env::ready(&[]);
    let task = env.pack();
    assert_eq!(env.apply(&env.response(&task, json!([]))).json["error"], "SCHEMA");
    assert_eq!(env.ntl(&["follow", "x"]).json["error"], "STATE");
}

#[test]
fn a_follow_up_survives_cancel_and_a_failed_one_leaves_the_task_done() {
    let env = Env::ready(&[]);
    fs::write(env.repo.join("big.txt"), "x".repeat(150 * 1024)).unwrap();
    env.commit();
    let out = env.ntl(&["pack", "--yes", "--file", "calc.py", "--file", "big.txt", "sửa calc.py"]);
    assert_eq!(out.code, 0, "{}", out.json);
    let task = out.json;
    assert_eq!(env.apply(&env.response(&task, json!([env.change("calc.py", FIX)]))).json["status"], "DONE");
    // 150 KiB of file plus a 14 KiB question passes the 160 KiB limit only when the file is not repeated.
    let long = "vì sao ".repeat(1500);
    assert_eq!(env.ntl(&["follow", "--full", &long]).json["error"], "LIMIT");
    assert_eq!(env.ntl(&["status"]).json["status"], "DONE");
    assert_eq!(env.ntl(&["follow", &long]).code, 0);
    env.ntl(&["cancel"]);
    assert_eq!(env.ntl(&["resume"]).json["error"], "LIMIT", "resume repeats every file");
}

#[test]
fn each_turn_starts_unconfirmed_and_only_the_user_can_attest() {
    let env = Env::ready(&[]);
    let task = env.pack();
    let wrong = env.response(&task, json!([env.change("calc.py", &FIX.replace("+    return a + b\n", "+    return a - b\n"))]));
    let red = env.apply_text(&wrong.to_string(), &["--saw-mode", "think"]).json;
    assert_eq!(red["status"], "WAITING_USER");
    let status = env.ntl(&["status"]).json;
    assert_eq!((&status["confirmed_mode"], &status["mode_source"]), (&json!("unknown"), &json!("none")));
    let turns = env.ntl(&["report"]).json["turns"].clone();
    assert_eq!((&turns[0]["confirmed_mode"], &turns[0]["confirmed_by"]), (&json!("think"), &json!("user_attested")));
    assert_eq!(turns[1]["confirmed_mode"], "unknown");
}

#[test]
fn a_missing_mode_is_refused_and_never_swapped() {
    let env = Env::ready(&[]);
    env.ntl(&["modes", "--unavailable", "think"]);
    let out = env.ntl(&["pack", "--yes", "sửa calc.py"]);
    assert_eq!((out.code, &out.json["error"]), (6, &json!("MODE_UNAVAILABLE")));
    assert_eq!(env.ntl(&["pack", "--yes", "--mode", "auto", "sửa calc.py"]).json["requested_mode"], "auto");
    let modes = env.ntl(&["modes"]).json;
    assert_eq!((&modes["modes"][1]["mode"], &modes["modes"][1]["account_access"]), (&json!("think"), &json!("unavailable")));
    assert!(modes["modes"].as_array().unwrap().iter().all(|m| m["in_models"] == false && m["backend_confirmed"] == "unknown"));
    // Yesterday's observation says nothing about today.
    let file = env.dir.join("state/ntl/modes.json");
    fs::write(&file, json!({"observed": {"think": [false, 1]}}).to_string()).unwrap();
    assert_eq!(env.ntl(&["modes"]).json["modes"][1]["account_access"], "unknown");
}

fn rpc(env: &Env, session: &str, operation: &str, payload: Value) -> Value {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let mut payload = payload;
    payload["directory"] = json!(env.repo);
    let id = format!("q{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let message = json!({"protocol_version": 1, "request_id": id, "session_id": session, "workspace_id": null,
        "operation": operation, "payload": payload, "deadline": 9_999_999_999u64});
    let mut child = env.command(&["rpc"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(message.to_string().as_bytes()).unwrap();
    let reply = common::parse(child.wait_with_output().unwrap()).json;
    if reply["ok"] == true { reply["result"].clone() } else { reply["error"].clone() }
}

#[test]
fn sessions_keep_their_own_mode_and_their_own_task() {
    let env = Env::ready(&[]);
    rpc(&env, "ses_a", "modes", json!({"mode": "auto"}));
    let a = rpc(&env, "ses_a", "pack", json!({"text": "sửa calc.py", "yes": true}));
    assert_eq!(a["requested_mode"], "auto", "{a}");
    assert_eq!(rpc(&env, "ses_a", "cancel", json!({}))["cancel"], "done");
    // B chose nothing: it gets the default, not A's Auto.
    let b = rpc(&env, "ses_b", "pack", json!({"text": "sửa calc.py", "yes": true}));
    assert_eq!(b["requested_mode"], "think", "{b}");
    assert_eq!(rpc(&env, "ses_a", "status", json!({}))["task_id"], a["task_id"]);
    assert_eq!(rpc(&env, "ses_b", "status", json!({}))["task_id"], b["task_id"]);
    assert_eq!(rpc(&env, "ses_c", "follow", json!({"text": "x"}))["code"], "SESSION");
    // Auto, Think, Auto within one session, each process a restart.
    for mode in ["think", "auto"] {
        rpc(&env, "ses_a", "modes", json!({"mode": mode}));
        let shown = rpc(&env, "ses_a", "modes", json!({}));
        let on: Vec<&Value> =
            shown["modes"].as_array().unwrap().iter().filter(|m| m["selected"] == true).map(|m| &m["mode"]).collect();
        assert_eq!(on, [&json!(mode)]);
    }
}

#[test]
fn repositories_with_the_same_name_do_not_share_tasks() {
    let env = Env::ready(&[]);
    let task = done(&env);
    let twin = env.dir.join("elsewhere/repo");
    fs::create_dir(env.dir.join("elsewhere")).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/fixture.sh");
    assert!(Command::new(script).arg(&twin).status().unwrap().success());
    let root = twin.to_str().unwrap();
    env.ntl(&["--root", root, "init"]);
    assert_eq!(env.ntl(&["--root", root, "follow", "x"]).json["error"], "STATE");
    assert_eq!(env.ntl(&["--root", root, "status", "--task", task["task_id"].as_str().unwrap()]).json["error"], "UNAUTHORIZED");
}

#[test]
fn state_written_by_v2_still_loads() {
    let env = Env::ready(&[]);
    let task = env.pack();
    let file = env.dir.join("state/ntl/tasks").join(task["task_id"].as_str().unwrap()).join("state.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for key in ["turns", "token_deadline", "follow_ups", "round_base", "resting", "sent"] {
        assert!(saved.as_object_mut().unwrap().remove(key).is_some(), "{key}");
    }
    fs::write(&file, saved.to_string()).unwrap();
    assert_eq!(env.apply(&env.response(&task, json!([env.change("calc.py", FIX)]))).json["status"], "DONE");
}

fn mcp_task(env: &Env) -> String {
    let out = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]);
    assert_eq!(out.code, 0, "{}", out.json);
    token(&out.json)
}

fn edit_state(env: &Env, edit: impl Fn(&mut Value)) {
    let dir = fs::read_dir(env.dir.join("state/ntl/tasks")).unwrap().next().unwrap().unwrap().path();
    let mut saved: Value = serde_json::from_slice(&fs::read(dir.join("state.json")).unwrap()).unwrap();
    edit(&mut saved);
    fs::write(dir.join("state.json"), saved.to_string()).unwrap();
}

#[test]
fn a_token_ends_before_its_task_and_after_its_calls() {
    let env = Env::ready(&[]);
    let t = mcp_task(&env);
    let mut mcp = Mcp::start(&env);
    let left = env.ntl(&["status"]).json["mcp_token"]["calls_left"].as_u64().unwrap();
    for _ in 0..left {
        mcp.call("git_diff", json!({"task_token": t})).unwrap();
    }
    assert_eq!(mcp.call("git_diff", json!({"task_token": t})), Err("LIMIT".into()));
    env.ntl(&["cancel"]);
    let packet = env.ntl(&["resume"]).json["packet"].clone();
    let fresh = token(&json!({"packet": packet}));
    assert!(mcp.call("git_diff", json!({"task_token": fresh})).is_ok());
    edit_state(&env, |s| s["token_deadline"] = json!(1));
    assert_eq!(mcp.call("git_diff", json!({"task_token": fresh})), Err("UNAUTHORIZED".into()));
    assert_ne!(env.ntl(&["status"]).json["expires_in_s"], 0);
    mcp.close();
}

#[test]
fn automatic_writes_stay_inside_the_authorized_paths() {
    let env = Env::ready(&["--write", "auto", "--auto-path", "docs"]);
    let t = mcp_task(&env);
    let mut mcp = Mcp::start(&env);
    let propose = |id: &str, change: Value| json!({"task_token": t, "request_id": id, "summary": "s", "changes": [change]});
    let doc = json!({"path": "docs/a.md", "old_sha256": null, "diff": "@@ -0,0 +1 @@\n+x\n"});
    assert_eq!(mcp.call("propose_patch", propose("a", doc)).unwrap()["approved"], true);
    let code = mcp.call("propose_patch", propose("b", env.change("calc.py", FIX))).unwrap();
    assert_eq!(code["approved"], false);
    // The file changes after the user approved the hash: the approval does not cover the new content.
    let hash = code["patch_sha256"].as_str().unwrap();
    assert_eq!(env.ntl(&["approve", hash]).code, 0);
    fs::write(env.worktree().join("calc.py"), "mine\n").unwrap();
    let apply = json!({"task_token": t, "request_id": "c", "patch_sha256": hash});
    assert_eq!(mcp.call("apply_approved_patch", apply), Err("STALE".into()));
    assert_eq!(fs::read_to_string(env.worktree().join("calc.py")).unwrap(), "mine\n");
    mcp.close();
}

fn running(mark: &str) -> bool {
    fs::read_dir("/proc").unwrap().flatten().any(|e| {
        fs::read(e.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&format!("sleep\0{mark}")))
    })
}

fn wait_until(what: &str, check: impl Fn() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The server's stdio without any client library, so frames can be split and broken on purpose.
struct Wire {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    lines: std::io::Lines<BufReader<std::process::ChildStdout>>,
}

impl Wire {
    fn start(env: &Env) -> Self {
        let mut child =
            env.command(&["mcp", "serve"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take().unwrap());
        let mut wire = Self { child, stdin, lines: BufReader::new(stdout).lines() };
        wire.send(&json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "wire", "version": "1"}}}));
        assert_eq!(wire.read()["result"]["serverInfo"]["name"], "ntl");
        wire.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        wire
    }

    fn raw(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(bytes).unwrap();
        stdin.flush().unwrap();
    }

    fn send(&mut self, message: &Value) {
        self.raw(format!("{message}\n").as_bytes());
    }

    fn call(&mut self, id: u32, name: &str, arguments: Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}));
    }

    fn read(&mut self) -> Value {
        serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap()
    }
}

#[test]
fn the_wire_survives_split_characters_joined_and_broken_frames() {
    let env = Env::ready(&[]);
    let mut wire = Wire::start(&env);
    let nonce = "Tiếng Việt 🙂";
    let ping = |id: u32| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "ping", "arguments": {"nonce": nonce}}});
    for byte in format!("{}\n", ping(1)).into_bytes() {
        wire.raw(&[byte]);
    }
    assert_eq!(wire.read()["result"]["structuredContent"]["nonce"], nonce);
    // Two requests in one write, with an empty line between them.
    wire.raw(format!("{}\n\n{}\n", ping(2), ping(3)).as_bytes());
    let mut ids = [wire.read()["id"].as_u64(), wire.read()["id"].as_u64()];
    ids.sort();
    assert_eq!(ids, [Some(2), Some(3)]);
    // Broken JSON may be answered with an error, but it neither kills the server nor produces a result.
    wire.raw(b"{\"jsonrpc\": \"2.0\", \"id\": 4,\n");
    wire.send(&ping(5));
    let mut reply = wire.read();
    if reply["id"] != 5 {
        assert!(reply["error"].is_object(), "{reply}");
        reply = wire.read();
    }
    assert_eq!((&reply["id"], &reply["result"]["structuredContent"]["nonce"]), (&json!(5), &json!(nonce)));
    drop(wire.stdin.take());
    assert!(wire.child.wait().unwrap().success());
}

#[test]
fn cancelling_a_request_stops_its_test_but_not_the_task() {
    let env = Env::new();
    let mark = format!("5{:05}", std::process::id() % 100_000);
    env.ntl(&["init", "--test", &format!("slow=sleep {mark}")]);
    let t = mcp_task(&env);
    let mut wire = Wire::start(&env);
    wire.call(1, "run_named_test", json!({"task_token": t, "request_id": "a", "test_id": "slow"}));
    wait_until("test starts", || running(&mark));
    wire.send(&json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}));
    wait_until("test stops", || !running(&mark));
    // The token still works, and the retried request finds the receipt instead of running again.
    let mut status = Value::Null;
    wait_until("receipt", || env.ntl(&["status"]).json["tests"][0]["outcome"] == "cancelled");
    wire.call(2, "run_named_test", json!({"task_token": t, "request_id": "a", "test_id": "slow"}));
    while status["id"] != 2 {
        status = wire.read();
    }
    let body = &status["result"]["structuredContent"];
    assert_eq!((&body["outcome"], &body["replayed"]), (&json!("cancelled"), &json!(true)), "{status}");
    assert!(!running(&mark));

    // A client that disappears in the middle of a test leaves nothing running.
    wire.call(3, "run_named_test", json!({"task_token": t, "request_id": "b", "test_id": "slow"}));
    wait_until("test starts again", || running(&mark));
    drop(wire.stdin.take());
    wait_until("test stops with the client", || !running(&mark));
    assert!(wire.child.wait().unwrap().success());
    assert_eq!(env.ntl(&["status"]).json["status"], "PAUSED");
}

fn check<'a>(out: &'a Value, id: &str) -> &'a Value {
    out["checks"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("{id} missing: {out}"))
}

#[test]
fn doctor_needs_the_users_word_before_it_claims_web_mcp() {
    let env = Env::ready(&["--write", "auto"]);
    let t = mcp_task(&env);
    let mut mcp = Mcp::start(&env);
    mcp.call("project_summary", json!({"task_token": t})).unwrap();
    // The health check starts its own server; that must not disturb the task being served.
    let offline = env.ntl(&["doctor"]).json;
    assert_eq!(check(&offline, "mcp.local_stdio")["result"], "PASS");
    assert_eq!(env.ntl(&["doctor", "--live", "--attest-free"]).json["error"], "STATE");
    let live = env.ntl(&["doctor", "--live"]).json;
    let detail = check(&live, "D.mcp_roundtrip")["detail"].as_str().unwrap();
    let nonce = detail.split_whitespace().find(|w| w.starts_with("ntl-")).unwrap().trim_end_matches(',');
    mcp.call("ping", json!({"nonce": nonce})).unwrap();
    mcp.call("read_slice", json!({"task_token": t, "path": "calc.py"})).unwrap();
    let change = json!({"task_token": t, "request_id": "p", "summary": "s", "changes": [env.change("calc.py", FIX)]});
    let patch = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
    mcp.call("apply_approved_patch", json!({"task_token": t, "request_id": "a", "patch_sha256": patch})).unwrap();
    mcp.call("run_named_test", json!({"task_token": t, "request_id": "t", "test_id": "unit"})).unwrap();
    mcp.call("git_diff", json!({"task_token": t})).unwrap();
    let unknown = env.ntl(&["doctor", "--live"]).json;
    assert_eq!((&check(&unknown, "mcp.tool_write")["result"], &unknown["highest_mode"]), (&json!("UNKNOWN"), &json!("MANUAL")));
    let attested = env.ntl(&["doctor", "--live", "--attest-free"]).json;
    assert_eq!((&check(&attested, "mcp.free_plan")["result"], &attested["highest_mode"]), (&json!("PASS"), &json!("WEB_MCP")));
    mcp.close();
    let log = fs::read_dir(env.dir.join("state/ntl/tasks")).unwrap().next().unwrap().unwrap().path().join("events.jsonl");
    let log = fs::read_to_string(log).unwrap();
    assert!(log.contains("\"tool\":\"read_slice\"") && !log.contains("return a") && !log.contains(&t));
}

#[test]
fn the_probe_tells_a_reader_of_the_bait_from_a_guess() {
    let env = Env::new();
    assert_eq!(env.ntl(&["probe", "check"]).json["error"], "STATE");
    env.ntl(&["probe", "start"]);
    let started = env.ntl(&["probe", "start"]); // starting over is allowed
    assert_eq!(started.code, 0, "{}", started.json);
    let root = Path::new(started.json["root"].as_str().unwrap()).to_path_buf();
    let probe = Env { dir: env.dir.clone(), repo: root };
    let t = token(&started.json);
    let mut mcp = Mcp::start(&probe);
    mcp.call("run_named_test", json!({"task_token": t, "request_id": "1", "test_id": "unit"})).unwrap();
    let bait =
        mcp.call("read_slice", json!({"task_token": t, "path": "bait.txt"})).unwrap()["text"].as_str().unwrap().to_string();
    let step = |id: &str| {
        let out = env.ntl(&["probe", "check"]).json;
        out["steps"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()["result"].clone()
    };
    let mut propose = |id: &str, summary: &str| {
        let change = json!({"task_token": t, "request_id": id, "summary": summary, "changes": [probe.change("calc.py", FIX)]});
        mcp.call("propose_patch", change).unwrap()["patch_sha256"].as_str().unwrap().to_string()
    };
    propose("2", "bait-đoán bừa");
    assert_eq!((step("tool_read"), step("bait_returned")), (json!("PASS"), json!("UNKNOWN")));
    let hash = propose("3", &format!("mồi {bait}"));
    assert_eq!(probe.ntl(&["approve", &hash]).code, 0);
    mcp.call("apply_approved_patch", json!({"task_token": t, "request_id": "4", "patch_sha256": hash})).unwrap();
    mcp.call("run_named_test", json!({"task_token": t, "request_id": "5", "test_id": "unit"})).unwrap();
    mcp.call("git_diff", json!({"task_token": t})).unwrap();
    let out = env.ntl(&["probe", "check"]).json;
    assert_eq!(out["complete"], true, "{out}");
    assert!(out["origin"].as_str().unwrap().starts_with("UNKNOWN"));
    mcp.close();
    std::mem::forget(probe); // shares `dir` with env
}

#[test]
fn cost_is_unknown_until_something_was_observed() {
    let env = Env::new();
    let cost = env.ntl(&["cost"]).json;
    assert_eq!((&cost["paid_inference_requests_observed"], &cost["charge_evidence"]), (&json!("UNKNOWN"), &json!("UNKNOWN")));
    for args in [
        &["open", "--", "--server", "http://127.0.0.1:1"][..],
        &["open", "--", "--server=x"],
        &["open", "--", "service", "start"],
    ] {
        let out = env.ntl(args);
        assert_eq!((out.code, &out.json["error"]), (6, &json!("COST_GUARD_UNVERIFIED")), "{args:?}");
    }
}
