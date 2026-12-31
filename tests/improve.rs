mod common;

use common::{Env, parse, sha};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn workspace_of(env: &Env) -> String {
    let file = fs::read_dir(env.dir.join("config/ntl/projects")).unwrap().next().unwrap().unwrap().path();
    file.file_stem().unwrap().to_str().unwrap().to_string()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A task as ntl stores it: red, then red again with the same failure, then green, after one approval wait.
fn task(env: &Env, id: &str, workspace: &str, at: u64, status: &str) {
    let run = |outcome: &str, fingerprint: &str, tree: &str| {
        json!({"test_id": "unit", "outcome": outcome, "exit_code": 1, "duration_ms": 5, "output": "SECRET-OUTPUT",
            "fingerprint": fingerprint, "limits": "", "tree": tree, "at": at})
    };
    let dir = env.dir.join("state/ntl/tasks").join(id);
    let record = json!({
        "schema_version": 1, "task_id": id, "workspace_id": workspace, "worktree": "/gone/PRIVATE-PATH", "base_sha": "base",
        "channel": "manual", "requested_mode": "think", "confirmed_mode": "unknown", "mode_source": "none",
        "status": status, "reason": "PRIVATE-REASON", "created_at": at, "deadline": at + 60, "generation": 3, "round": 2,
        "files": ["PRIVATE-FILE.rs"], "token_sha256": null, "oc_session": null, "rpc_request": null, "proposals": {},
        "receipts": {"r": {"content_sha256": "x", "result": {"applied": true, "files": [{"path": "PRIVATE-FILE.rs"}]}}},
        "runs": [run("failed", "f", "one"), run("timeout", "f", "two"), run("passed", "g", "three")], "user_pastes": 1,
    });
    write(&dir.join("state.json"), &record.to_string());
    write(&dir.join("events.jsonl"), "{\"at\":1,\"event\":\"proposed\",\"detail\":{\"approved\":false}}\n");
}

/// A relay link whose last turn went through a refused automatic send.
fn turn(env: &Env, link: &str, workspace: &str, at_ms: u64, task_id: &str) {
    let record = json!({
        "schema_version": 1, "link_id": link, "workspace_id": workspace, "session": "s", "mode": "think",
        "created_at": at_ms / 1000, "account_epoch": "", "code_sha256": "", "card": null,
        "turn": {"id": link, "key": "PRIVATE-KEY", "state": "ANSWERED", "text": null, "token_sha256": "t", "task_id": task_id,
            "deadline": at_ms / 1000 + 100, "answer": "PRIVATE-ANSWER", "answer_sha256": null,
            "trail": [["QUEUED", at_ms], ["DELIVERED", at_ms + 30_000], ["NEEDS_CLICK", at_ms + 31_000],
                ["DELIVERED", at_ms + 32_000], ["STARTED", at_ms + 40_000], ["ANSWERED", at_ms + 100_000]]},
    });
    write(&env.dir.join("state/ntl/relay").join(link).join("link.json"), &record.to_string());
}

#[test]
fn numbers_come_from_the_records_and_keep_no_text() {
    let env = Env::ready(&[]);
    let w = workspace_of(&env);
    task(&env, "aaaa1111", &w, now() - 100, "DONE");
    task(&env, "bbbb2222", &w, now() - 90, "FAILED");
    task(&env, "cccc3333", "ffffffffffffffff", now() - 80, "DONE");
    task(&env, "dddd4444", &w, now() - 40 * 86400, "DONE");
    turn(&env, "0123456789abcdef", &w, (now() - 200) * 1000, "aaaa1111");
    write(
        &env.dir.join("state/ntl/cost/1.json"),
        &json!({"attempt_id": "a1", "started_at": now() - 10, "reason": {"code": "COST_GUARD_UNVERIFIED", "message": "PRIVATE-MESSAGE"}})
            .to_string(),
    );

    let out = env.ntl(&["improve", "show"]);
    assert_eq!(out.code, 0, "{}", out.json);
    let j = &out.json;
    // The other project's task and the one older than 30 days are not counted.
    assert_eq!(j["tasks"], 2, "{j}");
    assert_eq!(j["outcomes"], json!({"DONE": 1, "FAILED": 1}));
    assert_eq!((&j["rounds_per_task"], &j["red_green"], &j["repeated_failures"]), (&json!(2.0), &json!(2), &json!(2)));
    // Both wrote the same file from the same commit.
    assert_eq!((&j["conflicts"], &j["approvals"], &j["test_timeouts"]), (&json!(2), &json!(2), &json!(2)));
    assert_eq!((&j["needs_click"], &j["waiting_card"], &j["delivery_unknown"]), (&json!(1), &json!(1), &json!(0)));
    assert_eq!(j["open_rejections"], json!({"COST_GUARD_UNVERIFIED": 1}));
    assert_eq!(j["latency"]["request_to_started"], json!({"samples": 1, "p50_ms": 40_000, "p95_ms": 40_000}));
    assert_eq!(j["latency"]["started_to_answered"]["p50_ms"], 60_000);
    assert_eq!(env.ntl(&["improve", "show", "--all"]).json["tasks"], 3);

    for file in fs::read_dir(env.dir.join("state/ntl/metrics")).unwrap() {
        let text = fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!text.contains("PRIVATE") && !text.contains("SECRET"), "{text}");
    }
    // A record that goes away stays counted; a shorter retention drops nothing that is from today.
    fs::remove_dir_all(env.dir.join("state/ntl/tasks/aaaa1111")).unwrap();
    assert_eq!(env.ntl(&["settings", "metrics_days", "2"]).code, 0);
    assert_eq!(env.ntl(&["improve", "show"]).json["tasks"], 2);
}

#[test]
fn old_days_expire_and_clear_and_off_forget() {
    let env = Env::ready(&[]);
    let w = workspace_of(&env);
    task(&env, "aaaa1111", &w, now() - 5 * 86400, "DONE");
    task(&env, "bbbb2222", &w, now() - 50, "DONE");
    assert_eq!(env.ntl(&["improve", "show"]).json["tasks"], 2);
    fs::remove_dir_all(env.dir.join("state/ntl/tasks/aaaa1111")).unwrap();
    env.ntl(&["settings", "metrics_days", "3"]);
    assert_eq!(env.ntl(&["improve", "show"]).json["tasks"], 1);
    env.ntl(&["settings", "metrics_days", "30"]);
    assert_eq!(env.ntl(&["improve", "show"]).json["tasks"], 1, "an expired day does not come back");

    let refused = env.ntl(&["improve", "clear"]);
    assert_eq!((refused.code, &refused.json["error"]), (3, &json!("NEEDS_CONFIRM")));
    assert_eq!(env.ntl(&["improve", "clear", "--yes"]).code, 0);
    assert_eq!(env.ntl(&["improve", "show"]).json["tasks"], 0, "cleared records are not gathered again");

    task(&env, "cccc3333", &w, now() + 5, "DONE");
    assert_eq!(env.ntl(&["improve", "show"]).json["tasks"], 1);
    assert_eq!(env.ntl(&["settings", "metrics", "off"]).code, 0);
    for command in ["show", "suggest"] {
        let j = env.ntl(&["improve", command]).json;
        assert_eq!(j["metrics"], "off");
        assert!(j["tasks"].is_null());
    }
    assert!(!env.dir.join("state/ntl/metrics").exists());
}

#[test]
fn suggestions_need_three_samples() {
    let env = Env::ready(&[]);
    let w = workspace_of(&env);
    task(&env, "aaaa1111", &w, now() - 100, "FAILED");
    task(&env, "bbbb2222", &w, now() - 90, "FAILED");
    let few = env.ntl(&["improve", "suggest"]).json;
    assert_eq!(few["findings"], json!([]), "{few}");
    assert!(few["note"].as_str().unwrap().contains("chưa đủ mẫu"));
    assert!(few["too_few"].as_array().unwrap().iter().any(|f| f["code"] == "TASK_FAILED" && f["count"] == 2));

    task(&env, "cccc3333", &w, now() - 80, "FAILED");
    let found = env.ntl(&["improve", "suggest"]).json;
    let failed = found["findings"].as_array().unwrap().iter().find(|f| f["code"] == "TASK_FAILED").unwrap().clone();
    assert_eq!(failed["count"], 3);
    assert_eq!(failed["evidence"], json!(["aaaa1111", "bbbb2222", "cccc3333"]));
    assert!(!failed["step"].as_str().unwrap().is_empty());
}

const PATCH_RS: &str = "pub fn double(x: u32) -> u32 {
    x * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles() {
        assert_eq!(double(2), 4);
        assert_eq!(double(0), 0);
    }
}
";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// A crate shaped like ntl, small enough to build in seconds, with things a copy must not carry.
fn source(env: &Env) -> PathBuf {
    let repo = env.dir.join("source");
    let file = |name: &str, text: &str| write(&repo.join(name), text);
    file("Cargo.toml", "[package]\nname = \"ntl\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    file("Cargo.lock", "version = 4\n\n[[package]]\nname = \"ntl\"\nversion = \"0.1.0\"\n");
    file("src/main.rs", "mod patch;\nmod policy;\n\nfn main() {\n    println!(\"{}\", patch::double(policy::one()));\n}\n");
    file("src/patch.rs", PATCH_RS);
    file("src/policy.rs", "pub fn one() -> u32 {\n    1\n}\n");
    file("docs/v1-report.json", "{}\n");
    file("scripts/check.sh", "true\n");
    file("tests/old.rs", "#[test]\nfn old() {}\n");
    file("notes.txt", "OLD-HISTORY-MARKER\n");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["remote", "add", "origin", "https://example.invalid/x.git"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "first"]);
    fs::remove_file(repo.join("notes.txt")).unwrap();
    file(".env", "A=1\n");
    file("src/leak.rs", &format!("// sk-{}\n", "a1".repeat(20)));
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "second"]);
    repo
}

fn ntl(env: &Env, args: &[&str]) -> common::Out {
    let mut command = env.command(args);
    // The temporary HOME would hide a toolchain installed by rustup.
    if std::env::var_os("RUSTUP_HOME").is_none() {
        command.env("RUSTUP_HOME", Path::new(&std::env::var_os("HOME").unwrap()).join(".rustup"));
    }
    parse(command.output().unwrap())
}

/// Apply one response to the task's current state; `changes` are (path, diff).
fn reply(env: &Env, root: &str, task: &Value, generation: u64, changes: &[(&str, &str)]) -> common::Out {
    let status = ntl(env, &["--root", root, "status", "--task", task["task_id"].as_str().unwrap()]).json;
    let tree = PathBuf::from(status["worktree"].as_str().unwrap());
    let changes: Vec<Value> = changes
        .iter()
        .map(|(path, diff)| json!({"path": path, "old_sha256": fs::read(tree.join(path)).ok().map(|b| sha(&b)), "diff": diff}))
        .collect();
    let response = json!({"schema_version": 1, "task_id": task["task_id"], "base_sha": task["base_sha"], "generation": generation,
        "changes": changes, "tests": ["unit"], "summary": "s"});
    let file = env.dir.join("response.json");
    fs::write(&file, response.to_string()).unwrap();
    ntl(env, &["--root", root, "apply", file.to_str().unwrap()])
}

#[test]
fn a_workspace_is_clean_guarded_and_judged() {
    let env = Env::new();
    let repo = source(&env);
    let from = repo.to_str().unwrap();
    let make = |dir: &Path| ntl(&env, &["improve", "workspace", dir.to_str().unwrap(), "--from", from]);

    let inside = make(&repo.join("copy"));
    assert_eq!((inside.code, &inside.json["error"]), (3, &json!("POLICY")));
    assert!(!repo.join("copy").exists());
    write(&env.dir.join("busy/keep.txt"), "mine");
    assert_eq!(make(&env.dir.join("busy")).json["error"], "POLICY");
    assert_eq!(fs::read_to_string(env.dir.join("busy/keep.txt")).unwrap(), "mine");

    let ws = env.dir.join("ws");
    let out = make(&ws);
    assert_eq!(out.code, 0, "{}", out.json);
    let dropped: Vec<&str> = out.json["dropped"].as_array().unwrap().iter().map(|d| d["path"].as_str().unwrap()).collect();
    assert!(dropped.contains(&".env") && dropped.contains(&"src/leak.rs"), "{dropped:?}");
    assert!(!ws.join(".env").exists() && !ws.join("src/leak.rs").exists() && !ws.join("notes.txt").exists());
    assert_eq!(git(&ws, &["remote"]), "");
    assert_eq!(git(&ws, &["log", "--all", "--format=%s"]).lines().count(), 1);
    assert_eq!(git(&ws, &["status", "--porcelain"]), "");
    let record: Value = serde_json::from_slice(
        &fs::read(env.dir.join(format!("config/ntl/projects/{}.json", out.json["workspace_id"].as_str().unwrap()))).unwrap(),
    )
    .unwrap();
    assert_eq!((&record["share_acknowledged"], &record["write_policy"]), (&json!(false), &json!("auto")));

    let root = ws.to_str().unwrap();
    let pack = |request: &str| {
        let out = ntl(&env, &["--root", root, "pack", "--yes", "--file", "src/patch.rs", request]);
        assert_eq!(out.code, 0, "{}", out.json);
        out.json
    };
    let first = pack("triple nữa");
    // The warm cache makes the sandboxed run of the copy work offline.
    assert_eq!(first["baseline"][0]["outcome"], "passed", "{first}");

    for path in ["src/policy.rs", "scripts/check.sh", "Cargo.toml", "docs/v1-report.json", "tests/old.rs", ".cargo/config.toml"] {
        let old = fs::read_to_string(ws.join(path)).unwrap();
        let line = old.lines().next().unwrap();
        let diff = format!("@@ -1 +1,2 @@\n {line}\n+// x\n");
        let refused = reply(&env, root, &first, 1, &[(path, &diff)]);
        assert_eq!((refused.code, &refused.json["error"]), (3, &json!("PROTECTED")), "{path}: {}", refused.json);
    }

    let red = reply(
        &env,
        root,
        &first,
        1,
        &[(
            "src/patch.rs",
            "@@ -12,3 +12,8 @@\n         assert_eq!(double(0), 0);\n     }\n+\n+    #[test]\n+    fn triples() {\n+        assert_eq!(triple(2), 6);\n+    }\n }\n@@ -1,3 +1,7 @@\n+pub fn triple(x: u32) -> u32 {\n+    x * 2\n+}\n+\n pub fn double(x: u32) -> u32 {\n     x * 2\n }\n",
        )],
    );
    // Hunks must be in file order.
    assert_eq!(red.json["error"], "PATCH", "{}", red.json);
    let red = reply(
        &env,
        root,
        &first,
        1,
        &[(
            "src/patch.rs",
            "@@ -1,3 +1,7 @@\n+pub fn triple(x: u32) -> u32 {\n+    x * 2\n+}\n+\n pub fn double(x: u32) -> u32 {\n     x * 2\n }\n@@ -12,3 +16,8 @@\n         assert_eq!(double(0), 0);\n     }\n+\n+    #[test]\n+    fn triples() {\n+        assert_eq!(triple(2), 6);\n+    }\n }\n",
        )],
    );
    assert_eq!(red.json["status"], "WAITING_USER", "{}", red.json);
    let green = reply(
        &env,
        root,
        &first,
        2,
        &[("src/patch.rs", "@@ -1,3 +1,3 @@\n pub fn triple(x: u32) -> u32 {\n-    x * 2\n+    x * 3\n }\n")],
    );
    assert_eq!(green.json["status"], "DONE", "{}", green.json);
    let id = first["task_id"].as_str().unwrap();
    let judged = ntl(&env, &["--root", root, "improve", "check", id]).json;
    assert_eq!(judged["verdict"], "pass", "{judged}");
    assert_eq!((&judged["red_before"], &judged["installed"]), (&json!("earlier_round"), &json!(false)));
    assert_eq!((&judged["tests_before"], &judged["tests_after"]), (&json!(1), &json!(2)));
    assert!(fs::read_to_string(judged["patch"].as_str().unwrap()).unwrap().contains("+pub fn triple"));
    assert!(!fs::read_to_string(repo.join("src/patch.rs")).unwrap().contains("triple"), "nothing reaches the source");

    let second = pack("nới test");
    let weak = reply(
        &env,
        root,
        &second,
        1,
        &[("src/patch.rs", "@@ -11,3 +11,2 @@\n         assert_eq!(double(2), 4);\n-        assert_eq!(double(0), 0);\n     }\n")],
    );
    assert_eq!(weak.json["status"], "DONE", "{}", weak.json);
    let judged = ntl(&env, &["--root", root, "improve", "check", second["task_id"].as_str().unwrap()]).json;
    assert_eq!(judged["verdict"], "fail", "{judged}");
    assert_eq!((&judged["asserts_before"], &judged["asserts_after"]), (&json!(2), &json!(1)));
    assert!(judged["reasons"].to_string().contains("assert"));

    let other = ntl(&env, &["--root", env.repo.to_str().unwrap(), "init"]);
    assert_eq!(other.code, 0);
    assert_eq!(ntl(&env, &["improve", "check", id]).json["error"], "STATE", "only in a workspace ntl made");
}
