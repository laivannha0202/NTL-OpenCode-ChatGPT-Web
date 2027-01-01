//! V6.2: Auto and Think side by side in one OpenCode session, each with a chat, a task, a patch and files of its own, and a
//! patch that meets a tree which moved on.
mod common;
#[path = "common/web.rs"]
mod web;
use common::{Env, FIX, Mcp};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::Stdio;
use web::*;

fn rpc(env: &Env, session: &str, operation: &str, payload: Value) -> Value {
    let mut body = json!({"directory": env.repo});
    body.as_object_mut().unwrap().extend(payload.as_object().unwrap().clone());
    let message = json!({"protocol_version": 1, "request_id": "q", "session_id": session, "workspace_id": null,
        "operation": operation, "payload": body, "deadline": 9_999_999_999u64});
    let mut child = env.command(&["rpc"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(message.to_string().as_bytes()).unwrap();
    let out = common::parse(child.wait_with_output().unwrap()).json;
    if out["ok"] == true { out["result"].clone() } else { out["error"].clone() }
}

fn to(mode: &str, mut ask: Value) -> Value {
    ask["model"] = json!(mode);
    ask
}

/// The link of one mode of a session.
fn link(web: &Web, session: &str, mode: &str) -> Option<Value> {
    web.links().into_iter().find(|l| l["session"] == session && l["mode"] == mode)
}

fn pair(web: &Web, mcp: &mut Mcp, session: &str, mode: &str) -> String {
    let code = until("a code", || link(web, session, mode)?["invite"].as_str().map(str::to_string));
    let reply = mcp.request("tools/call", json!({"name": "open_relay", "arguments": {"code": code}}));
    reply["result"]["_meta"]["ntl/card"].as_str().unwrap_or_else(|| panic!("{reply}")).into()
}

/// Fixes calc.py the way `diff` says and tests it, as ChatGPT would.
fn work(web: &Web, mcp: &mut Mcp, task: &str, diff: &str) -> Value {
    let change = json!({"task_token": task, "request_id": "p", "summary": "s", "changes": [web.env.change("calc.py", diff)]});
    let patch = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
    mcp.call("apply_approved_patch", json!({"task_token": task, "request_id": "a", "patch_sha256": patch})).unwrap();
    mcp.call("run_named_test", json!({"task_token": task, "request_id": "t", "test_id": "unit"})).unwrap()["task_status"].clone()
}

const OTHER_FIX: &str =
    "@@ -4,3 +4,3 @@\n def add(a, b):\n     \"\"\"Trả về a + b.\"\"\"\n-    return a + abs(b)\n+    return b + a\n";

#[test]
fn two_modes_of_one_session_share_nothing() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(
        json!([
            to("auto", ask("s1", 'a', text("auto sửa"))),
            to("think", ask("s1", 'b', text("think sửa"))),
            to("auto", ask("s1", 'c', text("auto hỏi tiếp"))),
        ]),
        &[],
    );
    let auto = pair(&web, &mut mcp, "s1", "auto");
    let (message, task, token) = receive(&mut mcp, &auto);
    assert!(message.contains("auto sửa"));
    assert_eq!(work(&web, &mut mcp, &task, FIX), "DONE");
    reply(&mut mcp, &token, "lời của AUTO").unwrap();
    host.wait(0, "lời của AUTO");

    // Auto's card is open and idle. The request for Think must not take that way, and asks for a chat of its own.
    let think = pair(&web, &mut mcp, "s1", "think");
    assert_eq!(mcp.call("relay_next", json!({"card": auto})).unwrap()["text"], Value::Null);
    let (message, other, second) = receive(&mut mcp, &think);
    assert!(message.contains("think sửa") && !message.contains("auto sửa") && !message.contains("lời của AUTO"), "{message}");
    assert_ne!(other.split('.').next(), task.split('.').next(), "a task of its own");
    let worktrees: Vec<Value> =
        ["auto", "think"].map(|m| rpc(&web.env, "s1", "report", json!({"mode": m}))["worktree"].clone()).into();
    assert_ne!(worktrees[0], worktrees[1]);
    assert_eq!(work(&web, &mut mcp, &other, OTHER_FIX), "DONE", "from the commit, not from Auto's patch");
    assert!(reply(&mut mcp, &token, "AUTO nói thêm").is_err(), "the first answer stands");
    reply(&mut mcp, &second, "lời của THINK").unwrap();
    assert!(!host.wait(1, "lời của THINK").contains("AUTO"));

    // Without a word about the mode a command means the last request. With one it means that mode's.
    let last = rpc(&web.env, "s1", "report", json!({}));
    assert_eq!((&last["requested_mode"], &last["turn"]["answer"]), (&json!("think"), &json!("lời của THINK")));
    assert_eq!(last["beside"][0]["mode"], "auto");
    let first = rpc(&web.env, "s1", "report", json!({"mode": "auto"}));
    assert_eq!(first["turn"]["answer"], "lời của AUTO");
    assert!(first["diff"].as_str().unwrap().contains("return a + b") && last["diff"].as_str().unwrap().contains("return b + a"));
    // Both changed one line of one file. Neither wins by itself.
    assert_eq!(rpc(&web.env, "s1", "take", json!({"text": last["diff_sha256"]}))["code"], "CONFLICT");

    // Back in Auto: its old chat, its old task.
    let (message, again, token) = receive(&mut mcp, &auto);
    assert!(message.contains("auto hỏi tiếp") && !message.contains("THINK"), "{message}");
    assert_eq!(again.split('.').next(), task.split('.').next());
    reply(&mut mcp, &token, "AUTO lần hai").unwrap();
    host.wait(2, "AUTO lần hai");
    assert_eq!(rpc(&web.env, "s1", "report", json!({}))["requested_mode"], "auto");
    for (mode, sent) in [("auto", 1), ("think", 1)] {
        let trail = link(&web, "s1", mode).unwrap()["turn"]["trail"].clone();
        assert_eq!(trail.as_array().unwrap().iter().filter(|s| s[0] == "SENT").count(), sent, "{mode}");
    }
}

#[test]
fn work_waiting_in_one_mode_neither_blocks_nor_is_closed_by_the_other() {
    let web = Web::new();
    web.env.ntl(&["init", "--write", "ask"]);
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let plan = json!([to("auto", ask("s1", 'a', text("auto đề xuất"))), to("think", ask("s1", 'b', text("think hỏi")))]);
    let host = web.host(plan, &[]);
    let auto = pair(&web, &mut mcp, "s1", "auto");
    let (_, task, token) = receive(&mut mcp, &auto);
    let change = json!({"task_token": task, "request_id": "p", "summary": "s", "changes": [web.env.change("calc.py", FIX)]});
    mcp.call("propose_patch", change).unwrap();
    reply(&mut mcp, &token, "chờ bạn duyệt").unwrap();
    host.wait(0, "CẦN DUYỆT");
    let think = pair(&web, &mut mcp, "s1", "think");
    let (_, _, token) = receive(&mut mcp, &think);
    reply(&mut mcp, &token, "think trả lời").unwrap();
    host.wait(1, "think trả lời");
    assert_eq!(rpc(&web.env, "s1", "status", json!({"mode": "auto"}))["status"], "NEEDS_APPROVAL");
}

#[test]
fn files_chosen_for_one_mode_wait_for_a_word_before_they_go_to_the_other() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    fs::write(web.env.repo.join("ghi.txt"), "nội dung khay").unwrap();
    let added = rpc(&web.env, "s1", "files", json!({"text": "add ghi.txt", "mode": "auto"}));
    assert!(added["preview"].as_str().unwrap().contains("cho auto"), "{added}");
    let host = web.host(json!([to("think", ask("s1", 'a', text("xem tệp")))]), &[]);
    let said = host.wait(0, "TRAY_MODE");
    assert!(said.starts_with("400") && said.contains("ghi.txt"), "{said}");
    assert_eq!((web.tray("s1").len(), web.tasks()), (1, 0), "nothing moved");
    assert_eq!(host.exit(), 0);
    assert_eq!(rpc(&web.env, "s1", "files", json!({"text": "use", "mode": "think"}))["moved"], 1);
    let _host = web.host(json!([to("think", ask("s1", 'b', text("xem tệp, lần nữa")))]), &[]);
    let think = pair(&web, &mut mcp, "s1", "think");
    let (message, _, _) = receive(&mut mcp, &think);
    assert_eq!(named(&message).len(), 1);
    assert!(web.tray("s1").is_empty());
}

#[test]
fn a_confirmation_that_runs_out_while_opencode_is_open_stops_only_its_own_mode() {
    let web = Web::new();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let proof = |mode: &str, age: u64| {
        let round = json!({"turn_id": "t", "link_id": "l", "workspace_id": "w", "session": "s", "task_id": "k", "card": "c",
            "conversation": null, "subject": null, "answered_at": now - age});
        json!({"account_epoch": "", "last": round, "confirmed": {"round": round, "seen": mode, "at": now - age}, "task_done_at": null})
    };
    let proofs = json!({"auto": proof("auto", 60), "think": proof("think", 7 * 24 * 3600 + 60)});
    fs::write(web.env.dir.join("state/ntl/web-proof.json"), proofs.to_string()).unwrap();
    web.put("s1", "a.txt", b"a");
    let plan = json!([to("think", ask("s1", 'a', text("quá hạn"))), to("auto", ask("s2", 'b', text("còn hạn")))]);
    let host = web.host(plan.clone(), &[("NTL_CONFIRMED", "auto,think")]);
    let said = host.wait(0, "MODE_UNVERIFIED");
    assert!(said.starts_with("400") && said.contains("7 ngày") && said.contains("CHƯA được gửi"), "{said}");
    assert_eq!((web.tray("s1").len(), link(&web, "s1", "think").unwrap()["turn"].clone()), (1, Value::Null));
    host.wait(1, "open_relay");
    drop(host);
    // On trial nobody vouched for it in the first place.
    let host = web.host(plan, &[("NTL_CONFIRMED", "auto")]);
    host.wait(0, "open_relay");
}

#[test]
fn an_answer_read_again_later_says_how_long_the_work_took_not_how_long_ago_it_was() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let same = json!([ask("s1", 'a', text("sửa"))]);
    let host = web.host(same.clone(), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, task, token) = receive(&mut mcp, &card);
    work(&web, &mut mcp, &task, FIX);
    reply(&mut mcp, &token, "đã sửa").unwrap();
    let seconds = |shown: String| -> u32 {
        let (_, rest) = shown.split_once("Thời gian: ").unwrap();
        rest.split(' ').next().unwrap().parse().unwrap()
    };
    let first = host.wait(0, "đoạn chat nhận cho yêu cầu này: 1");
    assert!(seconds(first) < 30);
    drop(host);
    fs::write(web.env.dir.join("clock"), "500").unwrap();
    let host = web.host(same, &[]);
    assert!(host.wait(0, "[DONE]").contains("đã sửa"));
    assert_eq!(mcp.call("relay_next", json!({"card": card})).unwrap()["text"], Value::Null, "ChatGPT was not asked again");
    assert!(!host.out(0).contains("Thời gian: 5"), "{}", host.out(0));
}

#[test]
fn work_on_an_old_commit_is_said_to_be_that() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(
        json!([ask("s1", 'a', text("sửa")), {"pause": "go", "session": "s1", "model": "auto", "trace": "b".repeat(32),
        "messages": [{"role": "user", "content": text("hỏi")}]}]),
        &[],
    );
    let card = web.pair(&mut mcp, "s1");
    let (_, task, token) = receive(&mut mcp, &card);
    work(&web, &mut mcp, &task, FIX);
    reply(&mut mcp, &token, "đã sửa").unwrap();
    assert!(!host.wait(0, "[DONE]").contains("COMMIT CŨ"));
    fs::write(web.env.repo.join("moi.txt"), "mới").unwrap();
    web.env.commit();
    host.go("go");
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "xong").unwrap();
    assert!(host.wait(1, "xong").contains("COMMIT CŨ"));
}

#[test]
fn another_mode_paused_during_admission_does_not_lose_the_new_request() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let scope = common::sha(json!([web.workspace(), "s1"]).to_string().as_bytes());
    let locks = web.env.dir.join("state/ntl/locks");
    fs::create_dir_all(&locks).unwrap();
    let lock = fs::File::create(locks.join(format!("request-{scope}.lock"))).unwrap();
    lock.lock().unwrap();
    let host = web.host(json!([ask("s1", 'a', text("lượt sau khi thức"))]), &[]);
    until("waiting to commit", || web.links().into_iter().find(|l| l["session"] == "s1"));
    std::thread::sleep(std::time::Duration::from_millis(2400));
    assert_eq!(web.tasks(), 0);
    drop(lock);
    let card = web.pair(&mut mcp, "s1");
    let (message, _, token) = receive(&mut mcp, &card);
    assert!(message.contains("lượt sau khi thức"));
    reply(&mut mcp, &token, "đã phục hồi").unwrap();
    host.wait(0, "đã phục hồi");
    assert_eq!(host.exit(), 0);
    assert_eq!(web.tasks(), 1);
}

#[test]
fn what_makes_two_requests_one() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let said = |words: &[&str]| -> Value {
        let all: Vec<Value> = words.iter().map(|w| json!({"role": "user", "content": text(w)})).collect();
        json!(all)
    };
    let ask = |trace: &str, words: &[&str]| json!({"session": "s1", "model": "auto", "trace": trace, "messages": said(words)});
    let none = "";
    // No header at all: the first try, the same try again, and the user typing the very same words once more.
    let host = web.host(json!([ask(none, &["chạy"]), ask(none, &["chạy"]), ask(none, &["chạy", "chạy"])]), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "lần một").unwrap();
    host.wait(0, "lần một");
    assert!(host.wait(1, "[DONE]").contains("lần một"), "the same answer, without a new message");
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "lần hai").unwrap();
    assert!(!host.wait(2, "lần hai").contains("lần một"));
    assert_eq!(host.exit(), 0);
    // A file in the tray belongs to the next request the user makes, not to a repeated one.
    web.put("s1", "a.txt", b"a");
    let host = web.host(json!([ask(none, &["chạy", "chạy"])]), &[]);
    host.wait(0, "lần hai");
    assert_eq!(web.tray("s1").len(), 1);
}

#[test]
fn a_request_that_reached_the_chat_is_not_sent_again_after_opencode_died() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let same = json!([ask("s1", 'a', text("sửa"))]);
    let host = web.host(same.clone(), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, _, token) = receive(&mut mcp, &card);
    drop(host);
    // The card notices before ChatGPT is done, and the very same request comes back in between.
    let noticed = |mcp: &mut Mcp| {
        until("the card to notice", || {
            let next = mcp.call("relay_next", json!({"card": card})).unwrap();
            next["stopped"].is_string().then_some(())
        })
    };
    noticed(&mut mcp);
    let host = web.host(same.clone(), &[]);
    host.wait(0, "KHÔNG GỬI LẠI");
    reply(&mut mcp, &token, "xong rồi").unwrap();
    assert!(host.wait(0, "[DONE]").contains("xong rồi"));
    assert_eq!(mcp.call("relay_next", json!({"card": card})).unwrap()["text"], Value::Null, "one message in all");
    drop(host);

    // ChatGPT never answers: the wait ends, and still nothing goes out without a word from the user.
    let host = web.host(json!([ask("s1", 'c', text("hỏi"))]), &[]);
    receive(&mut mcp, &card);
    drop(host);
    noticed(&mut mcp);
    fs::write(web.env.dir.join("clock"), "400").unwrap();
    let host = web.host(json!([ask("s1", 'c', text("hỏi")), ask("s1", 'd', text("hỏi"))]), &[]);
    assert!(host.wait(0, "[DONE]").contains("Gõ lại"), "{}", host.out(0));
    // The same words typed anew are a new request.
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "trả lời mới").unwrap();
    host.wait(1, "trả lời mới");
    mcp.close();
}

#[test]
fn a_card_that_vanishes_with_the_request_is_told_about_while_another_one_lives() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(
        json!([ask("s1", 'a', text("một")), {"pause": "go", "session": "s1", "model": "auto", "trace": "b".repeat(32),
        "messages": [{"role": "user", "content": text("hai")}]}]),
        &[],
    );
    let first = web.pair(&mut mcp, "s1");
    let (_, _, token) = receive(&mut mcp, &first);
    let answer = mcp.request("tools/call", json!({"name": "submit_reply", "arguments": {"turn_token": token, "text": "xong"}}));
    let second = answer["result"]["_meta"]["ntl/card"].as_str().unwrap().to_string();
    host.wait(0, "[DONE]");
    let clock = |s: &str| fs::write(web.env.dir.join("clock"), s).unwrap();
    let mut next = |card: &str| mcp.call("relay_next", json!({"card": card})).unwrap();
    next(&second);
    clock("21");
    host.go("go");
    until("the old card to get it", || next(&first)["text"].is_string().then_some(()));
    clock("45");
    next(&second);
    host.wait(1, "ĐANG CHỜ ĐOẠN CHAT NHẬN");
    clock("160");
    next(&second);
    host.wait(1, "DELIVERY_UNKNOWN");
    mcp.close();
}

#[test]
fn a_patch_is_tested_again_with_what_the_users_tree_has_become() {
    let env = Env::ready(&["--write", "auto"]);
    let pack = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]).json;
    let token = common::token(&pack);
    let mut mcp = Mcp::start(&env);
    let change = json!({"task_token": token, "request_id": "p", "summary": "s", "changes": [env.change("calc.py", FIX)]});
    let patch = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
    mcp.call("apply_approved_patch", json!({"task_token": token, "request_id": "a", "patch_sha256": patch})).unwrap();
    mcp.call("run_named_test", json!({"task_token": token, "request_id": "t", "test_id": "unit"})).unwrap();
    // Another file, so the patch still applies, and the two do not work together.
    let test = "import unittest\nfrom calc import add\n\nclass T(unittest.TestCase):\n    def test_x(self):\n        self.assertEqual(add(1, 1), 3)\n";
    fs::write(env.repo.join("tests/test_moi.py"), test).unwrap();
    env.git(&["add", "-A"]);
    env.git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "của tôi"]);
    let before = fs::read(env.repo.join("calc.py")).unwrap();
    let out = env.ntl(&["take", "--yes"]).json;
    assert!(out["error"] == "CONFLICT" && out["message"].as_str().unwrap().contains("ghép với cây chính"), "{out}");
    assert_eq!(fs::read(env.repo.join("calc.py")).unwrap(), before, "nothing written");
    fs::write(env.repo.join("tests/test_moi.py"), test.replace("3)", "2)")).unwrap();
    assert_eq!(env.ntl(&["take", "--yes"]).json["taken"], true, "an uncommitted change counts as well");
    mcp.close();
}
