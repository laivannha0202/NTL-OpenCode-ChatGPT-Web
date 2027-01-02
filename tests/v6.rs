//! V6: the card that moves with the answers, places at ChatGPT, taking a patch over, plans, circles and first runs.
mod common;
use common::{Env, FIX, Mcp, sha};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const MOCK: &[&str] = &["mcp", "serve", "--web", "--mock"];

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn workspace(env: &Env) -> String {
    sha(fs::canonicalize(&env.repo).unwrap().to_str().unwrap().as_bytes())[..16].into()
}

struct Link(PathBuf);

impl Link {
    /// A link with a request that waits, `age` milliseconds old.
    fn new(env: &Env, id: char, task: &Value, age: u64) -> Self {
        let id = id.to_string().repeat(16);
        let dir = env.dir.join("state/ntl/relay").join(&id);
        fs::create_dir_all(&dir).unwrap();
        let turn = json!({"id": format!("turn-{id}"), "key": "k", "state": "QUEUED", "text": "xin chào", "token_sha256": sha(b"turn"),
            "task_id": task, "deadline": now() + 600, "answer": null, "answer_sha256": null, "trail": [["QUEUED", now() * 1000 - age]]});
        let link = json!({"schema_version": 1, "link_id": id, "workspace_id": workspace(env), "session": format!("ses_{id}"), "mode": "auto",
            "created_at": now(), "code_at": now(), "account_epoch": "", "code_sha256": sha(b"code"), "card": null, "turn": turn});
        fs::write(dir.join("link.json"), link.to_string()).unwrap();
        Self(dir.join("link.json"))
    }

    fn read(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.0).unwrap()).unwrap()
    }

    fn id(&self) -> String {
        self.read()["link_id"].as_str().unwrap().into()
    }

    fn open(&self, mcp: &mut Mcp) -> String {
        card(&mcp.request("tools/call", json!({"name": "open_relay", "arguments": {"code": format!("{}.code", self.id())}})))
    }

    fn answer(&self, mcp: &mut Mcp, text: &str) -> Value {
        let arguments = json!({"turn_token": format!("{}.turn", self.id()), "text": text});
        mcp.request("tools/call", json!({"name": "submit_reply", "arguments": arguments}))
    }
}

fn card(reply: &Value) -> String {
    reply["result"]["_meta"]["ntl/card"].as_str().unwrap_or_else(|| panic!("no card in {reply}")).into()
}

fn next(mcp: &mut Mcp, card: &str) -> Result<Value, String> {
    mcp.call("relay_next", json!({"card": card}))
}

fn web_task(env: &Env) -> Value {
    env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]).json
}

#[test]
fn cards_of_one_chat_stand_in_for_each_other_and_a_request_leaves_once() {
    let env = Env::ready(&[]);
    let link = Link::new(&env, 'a', &web_task(&env)["task_id"], 0);
    let mut mcp = Mcp::with(&env, MOCK, "it");
    let first = link.open(&mut mcp);
    assert_eq!(next(&mut mcp, &first).unwrap()["text"], "xin chào");
    let answered = link.answer(&mut mcp, "xong");
    let second = card(&answered);
    let shown = answered["result"]["structuredContent"].to_string() + &answered["result"]["content"].to_string();
    assert!(!shown.contains(&second), "only the card itself may read its secret");
    assert!(!fs::read_to_string(&link.0).unwrap().contains(second.split_once('.').unwrap().1), "stored as a hash");
    // A host that shows no card for the answer must not lose the one it has.
    assert_eq!(next(&mut mcp, &first).unwrap()["turn_id"], Value::Null);
    // The same answer again is no second answer, and its card is as good.
    let again = link.answer(&mut mcp, "xong");
    assert_eq!(again["result"]["structuredContent"]["replayed"], true);
    let third = card(&again);
    let task = link.read()["turn"]["task_id"].as_str().unwrap().to_owned();
    let events = fs::read_to_string(env.dir.join("state/ntl/tasks").join(task).join("events.jsonl")).unwrap();
    let submissions: Vec<_> = events
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["detail"]["tool"] == "submit_reply")
        .map(|row| {
            assert_eq!(row["detail"]["turn_alias"], sha(b"turn-aaaaaaaaaaaaaaaa")[..16]);
            row["detail"]["result"].clone()
        })
        .collect();
    assert_eq!(submissions, [json!("ACCEPTED"), json!("REPLAYED")]);
    assert_eq!(next(&mut mcp, &second), Err("CLOSED".into()), "a card nobody can have seen");
    assert!(next(&mut mcp, &third).unwrap()["standby"].is_null(), "the newest is in charge");
    // The host drops cards that are out of view, so the first one stays ready.
    assert_eq!(next(&mut mcp, &first).unwrap()["standby"], true);
    let mut waiting = link.read();
    waiting["turn"] = json!({"id": "turn-b", "key": "k2", "state": "QUEUED", "text": "tiếp", "token_sha256": sha(b"b"),
        "task_id": "x", "deadline": now() + 600, "answer": null, "answer_sha256": null});
    fs::write(&link.0, waiting.to_string()).unwrap();
    assert_eq!(next(&mut mcp, &first).unwrap()["turn_id"], Value::Null, "one card posts, not two");
    fs::write(env.dir.join("clock"), "15").unwrap();
    assert_eq!(next(&mut mcp, &first).unwrap()["turn_id"], Value::Null, "a card that loads is quiet for a moment");
    fs::write(env.dir.join("clock"), "21").unwrap();
    assert_eq!(next(&mut mcp, &first).unwrap()["text"], "tiếp", "the newest has gone quiet");
    // It is back, and must neither get the request again nor take the other's silence for a lost message.
    fs::write(env.dir.join("clock"), "42").unwrap();
    assert_eq!(next(&mut mcp, &third).unwrap(), json!({"turn_id": null, "busy": true}));
    assert_eq!(link.read()["turn"]["state"], "DELIVERED");
    // The host may have dropped the first card with the request in its hands. The user has to hear about it.
    fs::write(env.dir.join("clock"), "152").unwrap();
    assert_eq!(next(&mut mcp, &third).unwrap(), json!({"turn_id": null, "busy": true}), "nobody gets it twice");
    assert_eq!(link.read()["turn"]["state"], "DELIVERY_UNKNOWN");
    assert_eq!(mcp.call("relay_sent", json!({"card": first, "turn_id": "turn-b", "outcome": "accepted"})).unwrap()["open"], true);
    mcp.close();
}

#[test]
fn requests_beyond_the_limit_wait_and_the_oldest_goes_first() {
    let env = Env::ready(&[]);
    assert_eq!(env.ntl(&["settings", "parallel", "1"]).json["settings"]["parallel"], 1);
    let task = web_task(&env)["task_id"].clone();
    let links = [Link::new(&env, 'a', &task, 3000), Link::new(&env, 'b', &task, 2000), Link::new(&env, 'c', &task, 1000)];
    let mut mcp = Mcp::with(&env, MOCK, "it");
    let cards: Vec<String> = links.iter().map(|l| l.open(&mut mcp)).collect();
    let mut got = |i: usize| next(&mut mcp, &cards[i]).unwrap()["text"].is_string();
    assert_eq!((got(2), got(1), got(0)), (false, false, true), "asked last, waiting longest");
    assert!(!got(1), "one is with ChatGPT");
    links[0].answer(&mut mcp, "xong");
    let mut got = |i: usize| next(&mut mcp, &cards[i]).unwrap()["text"].is_string();
    assert_eq!((got(2), got(1)), (false, true));
    mcp.close();
}

#[test]
fn a_finished_patch_is_taken_only_as_seen_and_never_over_other_changes() {
    let env = Env::ready(&["--write", "auto"]);
    let pack = web_task(&env);
    let mut mcp = Mcp::start(&env);
    assert_eq!(env.ntl(&["take", "--yes"]).json["error"], "STATE", "nothing changed yet");
    common::chain(&mut mcp, &env, &pack);
    let plan = env.ntl(&["take", "--dry-run"]).json;
    assert_eq!((&plan["taken"], &plan["files"]), (&json!(false), &json!(["calc.py"])));
    assert_eq!(env.ntl(&["take", "--yes", "--sha", &"0".repeat(64)]).json["error"], "NEEDS_CONFIRM");
    let original = fs::read_to_string(env.repo.join("calc.py")).unwrap();
    // Unsaved work of the user in the same file.
    fs::write(env.repo.join("calc.py"), original.clone() + "# của tôi\n").unwrap();
    assert_eq!(env.ntl(&["take", "--yes"]).json["error"], "CONFLICT");
    assert!(fs::read_to_string(env.repo.join("calc.py")).unwrap().ends_with("# của tôi\n"));
    fs::remove_file(env.repo.join("calc.py")).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", env.repo.join("calc.py")).unwrap();
    assert_eq!(env.ntl(&["take", "--yes"]).json["error"], "CONFLICT", "a symlink is not the file it was");
    fs::remove_file(env.repo.join("calc.py")).unwrap();
    fs::write(env.repo.join("calc.py"), &original).unwrap();
    // Another file of the user's is none of this patch's business.
    fs::write(env.repo.join("README.md"), "đang viết\n").unwrap();
    let taken = env.ntl(&["take", "--yes", "--sha", plan["diff_sha256"].as_str().unwrap()]).json;
    assert_eq!(taken["taken"], true, "{taken}");
    assert!(fs::read_to_string(env.repo.join("calc.py")).unwrap().contains("return a + b\n"));
    assert_eq!(fs::read_to_string(env.repo.join("README.md")).unwrap(), "đang viết\n");
    assert_eq!(env.git(&["log", "--oneline"]).lines().count(), 1, "nothing is committed");
    assert_eq!(env.ntl(&["report"]).json["patch_in"], "MAIN_TREE");
    // More work in the same task: what `take` wrote there is not somebody else's change.
    let more = env.ntl(&["follow", "đổi docstring"]).json;
    let t = common::token(&more);
    let old = mcp.call("read_slice", json!({"task_token": t, "path": "calc.py"})).unwrap()["sha256"].clone();
    let change = json!([{"path": "calc.py", "old_sha256": old, "diff": "@@ -4,2 +4,2 @@\n def add(a, b):\n-    \"\"\"Trả về a + b.\"\"\"\n+    \"\"\"Tổng.\"\"\"\n"}]);
    let hash = mcp
        .call("propose_patch", json!({"task_token": t, "request_id": "p9", "summary": "s", "changes": change}))
        .unwrap()["patch_sha256"]
        .clone();
    mcp.call("apply_approved_patch", json!({"task_token": t, "request_id": "a9", "patch_sha256": hash})).unwrap();
    mcp.call("run_named_test", json!({"task_token": t, "request_id": "t9", "test_id": "unit"})).unwrap();
    // A question that is called off undoes nothing.
    env.ntl(&["follow", "vì sao?"]);
    assert_eq!(env.ntl(&["cancel"]).json["status"], "DONE");
    let again = env.ntl(&["take", "--yes"]).json;
    assert_eq!(again["taken"], true, "{again}");
    mcp.close();
}

#[test]
fn a_patch_that_leads_back_to_a_red_state_ends_the_task() {
    let env = Env::ready(&["--write", "auto"]);
    let t = common::token(&web_task(&env));
    let mut mcp = Mcp::start(&env);
    let plan = mcp.call("set_plan", json!({"task_token": t, "steps": ["đọc calc.py", "sửa add"]})).unwrap();
    assert_eq!((&plan["planned"], &plan["rounds_left"]), (&json!(2), &json!(3)));
    assert_eq!(env.ntl(&["status"]).json["plan"][1], "sửa add");
    assert_eq!(mcp.call("set_plan", json!({"task_token": t, "steps": []})), Err("SCHEMA".into()));
    let mut n = 0;
    let mut patch = |mcp: &mut Mcp, from: &str, to: &str| {
        n += 1;
        let old = mcp.call("read_slice", json!({"task_token": t, "path": "calc.py"})).unwrap()["sha256"].clone();
        let diff = FIX.replace("return a + abs(b)", from).replace("return a + b\n", &format!("{to}\n"));
        let change = json!({"task_token": t, "request_id": format!("p{n}"), "summary": "s", "changes": [{"path": "calc.py", "old_sha256": old, "diff": diff}]});
        let hash = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
        let done =
            mcp.call("apply_approved_patch", json!({"task_token": t, "request_id": format!("a{n}"), "patch_sha256": hash}));
        done.map(|_| {
            mcp.call("run_named_test", json!({"task_token": t, "request_id": format!("t{n}"), "test_id": "unit"}))
                .map(|r| r["outcome"].clone())
        })
    };
    assert_eq!(patch(&mut mcp, "return a + abs(b)", "return a - b").unwrap(), Ok(json!("failed")));
    assert_eq!(patch(&mut mcp, "return a - b", "return a * b").unwrap(), Ok(json!("failed")));
    assert_eq!(patch(&mut mcp, "return a * b", "return a - b"), Err("LIMIT".into()));
    let status = env.ntl(&["status"]).json;
    assert_eq!(status["status"], "FAILED", "{status}");
    mcp.close();
}

#[test]
fn a_new_repository_shows_what_it_would_allow_and_saves_nothing_unasked() {
    let env = Env::new();
    fs::write(env.repo.join("package.json"), r#"{"scripts": {"test": "touch /tmp/ntl-must-not-run"}}"#).unwrap();
    env.commit();
    let out = env.command(&["go", "auto", "--dry-run"]).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success() && text.contains("unittest discover") && text.contains("npm test") && text.contains("Chưa lưu gì"),
        "{text}"
    );
    let refused = env.ntl(&["go", "auto"]);
    assert_eq!(refused.json["error"], "NEEDS_CONFIRM");
    assert_eq!(fs::read_dir(env.dir.join("config/ntl/projects")).unwrap().count(), 0);
    let nested = env.repo.join("tests");
    let out = Command::new(env!("CARGO_BIN_EXE_ntl"))
        .args(["go", "--dry-run"])
        .current_dir(nested)
        .env("HOME", env.dir.join("home"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&out.stdout).contains(env.repo.to_str().unwrap()),
        "the root of the repository, not the directory"
    );
}

#[test]
fn a_follow_up_on_green_work_may_test_first_and_still_change_things() {
    let env = Env::ready(&["--write", "auto"]);
    let mut mcp = Mcp::start(&env);
    let patch = |mcp: &mut Mcp, t: &str, n: &str, diff: &str| {
        let old = mcp.call("read_slice", json!({"task_token": t, "path": "calc.py"})).unwrap()["sha256"].clone();
        let change = json!({"task_token": t, "request_id": format!("p{n}"), "summary": "s", "changes": [{"path": "calc.py", "old_sha256": old, "diff": diff}]});
        let hash = mcp.call("propose_patch", change)?["patch_sha256"].clone();
        mcp.call("apply_approved_patch", json!({"task_token": t, "request_id": format!("a{n}"), "patch_sha256": hash}))
    };
    let test = |mcp: &mut Mcp, t: &str, n: &str| {
        mcp.call("run_named_test", json!({"task_token": t, "request_id": n, "test_id": "unit"})).unwrap()["task_status"].clone()
    };
    let t = common::token(&web_task(&env));
    patch(&mut mcp, &t, "1", FIX).unwrap();
    assert_eq!(test(&mut mcp, &t, "t1"), "DONE");
    let t = common::token(&env.ntl(&["follow", "thêm hàm trừ"]).json);
    assert_eq!(test(&mut mcp, &t, "t2"), "RUNNING", "green before any change");
    let more = "@@ -6 +6,5 @@\n-    return a + b\n+    return a + b\n+\n+\n+def tru(a, b):\n+    return a - b\n";
    assert_eq!(patch(&mut mcp, &t, "2", more).map(|r| r["applied"].clone()), Ok(json!(true)));
    assert_eq!(test(&mut mcp, &t, "t3"), "DONE");
    mcp.close();
}

#[test]
fn an_answer_with_a_miscopied_code_is_sent_back_and_one_with_the_task_code_counts() {
    let env = Env::ready(&[]);
    let task = web_task(&env);
    let link = Link::new(&env, 'a', &task["task_id"], 0);
    let mut mcp = Mcp::with(&env, MOCK, "it");
    let first = link.open(&mut mcp);
    let turn = next(&mut mcp, &first).unwrap()["turn_id"].clone();
    mcp.call("relay_sent", json!({"card": first, "turn_id": turn, "outcome": "accepted"})).unwrap();
    let id = "a".repeat(16);
    let mut say = |token: String| mcp.call("submit_reply", json!({"turn_token": token, "text": "xong"}));
    // Not STALE: that tells ChatGPT to stop, and the answer would be lost.
    assert_eq!(say(format!("{id}.sai")), Err("UNAUTHORIZED".into()));
    let t = common::token(&task);
    assert_eq!(say(format!("{id}.{}", t.split_once('.').unwrap().1)).unwrap()["accepted"], true);
    assert_eq!(link.read()["turn"]["answer"], "xong");
    assert!(say(t).is_err(), "the code went with the turn");
    mcp.close();
}
