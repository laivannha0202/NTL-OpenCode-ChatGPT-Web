//! The copy/paste channel, driven through the real binary, real Git and the real sandbox.
mod common;
use common::{Env, FIX, sha};
use serde_json::json;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[test]
fn red_then_green_without_touching_the_original() {
    let env = Env::ready(&[]);
    let before =
        (env.git(&["rev-parse", "HEAD"]), env.git(&["status", "--porcelain"]), fs::read(env.repo.join("calc.py")).unwrap());
    let task = env.pack();
    assert_eq!(task["baseline"][0]["outcome"], "failed");
    let response = env.response(&task, json!([env.change("calc.py", FIX)]));

    let dry = env.apply_text(&response.to_string(), &["--dry-run"]);
    assert_eq!((dry.code, &dry.json["dry_run"]), (0, &json!(true)));
    assert_eq!(env.ntl(&["report"]).json["diff"], "");

    // The way ChatGPT's reply is usually saved: prose around one fenced block.
    let done = env.apply_text(&format!("Đây là bản vá:\n\n```json\n{response}\n```\n"), &[]);
    assert_eq!((done.code, done.json["status"].as_str()), (0, Some("DONE")), "{}", done.json);
    let report = env.ntl(&["report"]).json;
    assert_eq!(report["changed_files"], json!(["calc.py"]));
    assert_eq!((&report["before"][0]["outcome"], &report["after"][0]["outcome"]), (&json!("failed"), &json!("passed")));
    assert!(report["diff"].as_str().unwrap().contains("-    return a + abs(b)\n+    return a + b\n"));

    let after =
        (env.git(&["rev-parse", "HEAD"]), env.git(&["status", "--porcelain"]), fs::read(env.repo.join("calc.py")).unwrap());
    assert_eq!(before, after);
    // The exported patch really applies to the original.
    env.git(&["apply", "--check", report["patch_file"].as_str().unwrap()]);

    // Same reply again: the old receipt, no second write. Same slot, other content: refused.
    let again = env.apply(&response);
    assert_eq!((again.code, &again.json["replayed"]), (0, &json!(true)));
    let other = env.response(&task, json!([env.change("calc.py", &FIX.replace("a + b\n", "b + a\n"))]));
    assert_eq!(env.apply(&other).json["error"], "ID_REUSE");
}

#[test]
fn wrong_fix_yields_a_new_packet_and_a_repeated_failure_stops() {
    let env = Env::ready(&[]);
    let task = env.pack();
    let first = env
        .apply(&env.response(&task, json!([env.change("calc.py", &FIX.replace("+    return a + b\n", "+    return a - b\n"))])));
    assert_eq!((first.code, first.json["status"].as_str()), (5, Some("WAITING_USER")));
    let packet = fs::read_to_string(first.json["next_packet"].as_str().unwrap()).unwrap();
    let current = fs::read(env.worktree().join("calc.py")).unwrap();
    assert!(packet.contains(&sha(&current)) && packet.contains("return a - b") && packet.contains("AssertionError"));

    let stale = env.response(&task, json!([env.change("calc.py", FIX)]));
    assert_eq!(env.apply(&stale).json["error"], "ID_REUSE");
    let mut next = env.response(
        &task,
        json!([{"path": "calc.py", "old_sha256": sha(&current),
        "diff": "@@ -5,2 +5,2 @@\n     \"\"\"Trả về a + b.\"\"\"\n-    return a - b\n+    return a - b + 0\n"}]),
    );
    next["generation"] = first.json["generation"].clone();
    let second = env.apply(&next);
    // Line text differs in no traceback line, so this is the same failure twice.
    assert_eq!(second.json["status"], "FAILED", "{}", second.json);
    assert!(second.json["reason"].as_str().unwrap().contains("hai lần"));
}

#[test]
fn malformed_and_stale_replies_change_nothing() {
    let env = Env::ready(&[]);
    let task = env.pack();
    let good = env.response(&task, json!([env.change("calc.py", FIX)]));
    let with = |key: &str, value: serde_json::Value| {
        let mut r = good.clone();
        r[key] = value;
        r.to_string()
    };
    let mut stale_file = env.change("calc.py", FIX);
    stale_file["old_sha256"] = json!("0".repeat(64));
    for (text, code) in [
        ("{\"schema_version\": 1,".to_string(), "SCHEMA"),
        ("không có khối mã".to_string(), "SCHEMA"),
        (format!("```json\n{good}\n```\n```json\n{good}\n```"), "SCHEMA"),
        (with("schema_version", json!(2)), "SCHEMA"),
        (with("shell", json!("rm -rf /")), "SCHEMA"),
        (with("tests", json!(["rm -rf /"])), "POLICY"),
        (with("base_sha", json!("f".repeat(40))), "STALE"),
        (with("generation", json!(9)), "STALE"),
        (with("task_id", json!("../../x")), "STATE"),
        (with("changes", json!([stale_file])), "STALE"),
        // The second change is invalid, so the valid first one must not land either.
        (with("changes", json!([env.change("calc.py", FIX), env.change("missing.py", FIX)])), "PATCH"),
    ] {
        let out = env.apply_text(&text, &[]);
        assert_eq!(out.json["error"], code, "{text}");
        assert_ne!(out.code, 0);
    }
    assert_eq!(env.ntl(&["report"]).json["diff"], "");
    assert_eq!(env.apply(&good).json["status"], "DONE");
}

#[test]
fn forbidden_paths_are_refused() {
    let env = Env::ready(&["--protect", "README.md"]);
    symlink("/etc/hostname", env.repo.join("link")).unwrap();
    fs::create_dir(env.repo.join("pkg")).unwrap();
    symlink("/tmp", env.repo.join("pkg/out")).unwrap();
    fs::write(env.repo.join(".env"), "X=1\n").unwrap();
    env.commit();
    let task = env.pack();
    fs::hard_link(env.worktree().join("calc.py"), env.dir.join("alias")).unwrap();
    let create = |path: &str| json!({"path": path, "old_sha256": null, "diff": "@@ -0,0 +1 @@\n+x\n"});
    for (change, code) in [
        (create("/etc/x"), "PATH"),
        (create("../x"), "PATH"),
        (create("a/../../x"), "PATH"),
        (create(".git/hooks/post-commit"), "PATH"),
        (create("sub/.GIT/config"), "PATH"),
        (create("a\nb"), "PATH"),
        (create("link"), "PATH"),
        (create("pkg/out/x"), "PATH"),
        (create(".gitmodules"), "PROTECTED"),
        (create(".github/workflows/x.yml"), "PROTECTED"),
        (create(".opencode/plugins/x.ts"), "PROTECTED"),
        (create("tests/conftest.py"), "PROTECTED"),
        (env.change("tests/test_calc.py", FIX), "PROTECTED"),
        (env.change("README.md", FIX), "PROTECTED"),
        (env.change(".env", FIX), "PROTECTED"),
        (env.change("calc.py", FIX), "PATH"), // hardlinked above
    ] {
        let out = env.apply(&env.response(&task, json!([change])));
        assert_eq!(out.json["error"], code, "{change}");
    }
    assert_eq!(env.ntl(&["report"]).json["diff"], "");
}

#[test]
fn secrets_never_enter_a_packet() {
    let env = Env::ready(&[]);
    let bait = format!("ghp_{}", "a1B2".repeat(9));
    fs::write(env.repo.join(".env"), format!("TOKEN={bait}\n")).unwrap();
    fs::write(env.repo.join("conf.py"), format!("T = '{bait}'\n")).unwrap();
    fs::write(env.repo.join("untracked.py"), "x = 1\n").unwrap();
    env.git(&["add", "-f", ".env", "conf.py"]);
    env.git(&["commit", "-qm", "bait"]);
    for (file, code) in [(".env", "SECRET"), ("conf.py", "SECRET"), ("untracked.py", "NOT_FOUND"), ("../repo/calc.py", "GIT")] {
        let out = env.ntl(&["pack", "--yes", "--file", file, "x"]);
        if file.starts_with("..") {
            // Git resolves it inside the repo or refuses it; either way nothing outside can be named.
            assert!(out.code != 0 || out.json["files"] == json!(["calc.py"]), "{}", out.json);
            env.ntl(&["cancel"]);
            continue;
        }
        assert_eq!(out.json["error"], code, "{file}");
        assert!(!out.json.to_string().contains(&bait));
    }
    assert_eq!(env.ntl(&["pack", "--yes", &format!("dùng {bait} trong calc.py")]).json["error"], "SECRET");
    // A blocked start must not hold the job slot.
    env.pack();
}

#[test]
fn sandbox_hides_network_home_and_secrets_and_redacts_output() {
    let env = Env::new();
    let outside = env.dir.join("canary");
    fs::write(&outside, "canary-value").unwrap();
    let bait = format!("sk-{}", "Zz9".repeat(10));
    fs::write(env.repo.join(".env"), &bait).unwrap();
    fs::write(
        env.repo.join("probe.py"),
        format!(
            "import os, socket\n\
             assert not os.path.exists({:?})\nassert not os.path.exists('.env')\nassert not os.path.exists('.git')\n\
             assert not os.path.exists('/run/user')\nassert set(os.environ) <= {{'PATH','HOME','LANG','CI','PYTHONDONTWRITEBYTECODE','PWD','LC_CTYPE'}}, os.environ\n\
             for target in [('1.1.1.1', 443), ('127.0.0.1', 22)]:\n    s = socket.socket(); s.settimeout(2)\n    assert s.connect_ex(target) != 0\n\
             open('calc.py', 'w').write('tampered')\nprint('sk-' + 'Zz9' * 10)\n",
            outside.to_str().unwrap()
        ),
    )
    .unwrap();
    env.commit();
    assert_eq!(env.ntl(&["init", "--test", "probe=python3 probe.py"]).code, 0);
    env.pack();
    let out = env.ntl(&["test", "probe"]);
    assert_eq!(out.code, 0, "{}", out.json);
    let output = out.json["tests"][0]["output"].as_str().unwrap();
    assert!(!output.contains(&bait) && output.contains("ĐÃ CHE"));
    // Test code wrote to its disposable copy only.
    assert_eq!(env.ntl(&["report"]).json["diff"], "");
}

#[test]
fn timeout_kills_the_whole_process_tree() {
    let env = Env::new();
    let mark = format!("3{:05}", std::process::id() % 100_000);
    let argv = json!(["sh", "-c", format!("setsid sleep {mark} & sleep {mark}")]);
    env.ntl(&["init", "--timeout", "1", "--test", &format!("hang={argv}")]);
    let started = Instant::now();
    assert_eq!(env.pack()["baseline"][0]["outcome"], "timeout");
    assert!(started.elapsed() < Duration::from_secs(8));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!running(&mark), "a sandboxed process survived the timeout");
}

fn running(needle: &str) -> bool {
    fs::read_dir("/proc").unwrap().flatten().any(|e| {
        fs::read(e.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&format!("sleep\0{needle}")))
    })
}

#[test]
fn cancel_stops_a_running_test_and_isolates_the_late_reply() {
    let env = Env::new();
    let mark = format!("4{:05}", std::process::id() % 100_000);
    env.ntl(&["init", "--test", "ok=true"]);
    let task = env.pack();
    env.ntl(&["init", "--test", &format!("slow=sleep {mark}")]);
    let child = env.command(&["test", "slow"]).stdout(Stdio::null()).spawn().unwrap();
    while !running(&mark) {
        std::thread::sleep(Duration::from_millis(20));
    }
    // A second writer is refused while the first holds the task.
    let good = env.response(&task, json!([env.change("calc.py", FIX)])).to_string().replace("\"unit\"", "\"ok\"");
    assert_eq!(env.apply_text(&good, &[]).json["error"], "BUSY");
    assert_eq!(env.ntl(&["cancel"]).json["cancel"], "done", "it waits for the test to die");
    assert_eq!(child.wait_with_output().unwrap().status.code(), Some(5));
    assert!(!running(&mark));
    assert_eq!(env.ntl(&["status"]).json["status"], "PAUSED");
    assert_eq!(env.apply_text(&good, &[]).json["error"], "STALE");
}

#[test]
fn resume_reissues_the_task_for_a_new_generation() {
    let env = Env::ready(&[]);
    let task = env.pack();
    env.ntl(&["cancel"]);
    let resumed = env.ntl(&["resume"]).json;
    assert_eq!((resumed["status"].as_str(), resumed["generation"].as_u64()), (Some("WAITING_USER"), Some(2)));
    let mut response = env.response(&task, json!([env.change("calc.py", FIX)]));
    assert_eq!(env.apply(&response).json["error"], "STALE");
    response["generation"] = json!(2);
    assert_eq!(env.apply(&response).json["status"], "DONE");
}

#[test]
fn crash_between_two_writes_needs_an_explicit_rollback() {
    let env = Env::ready(&[]);
    fs::write(env.repo.join("other.py"), "x = 1\n").unwrap();
    env.commit();
    let task = env.pack();
    let response =
        env.response(&task, json!([env.change("calc.py", FIX), env.change("other.py", "@@ -1 +1 @@\n-x = 1\n+x = 2\n")]));
    fs::write(env.dir.join("response.json"), response.to_string()).unwrap();
    let file = env.dir.join("response.json");
    let crashed = env.command(&["apply", file.to_str().unwrap()]).env("NTL_FAULT", "after-first-write").output().unwrap();
    assert_eq!(crashed.status.code(), Some(86));
    let tree = env.worktree();
    assert!(fs::read_to_string(tree.join("calc.py")).unwrap().contains("a + b\n"));

    assert_eq!(env.ntl(&["status"]).json["interrupted_write"], true);
    env.ntl(&["cancel"]); // must not clear the journal
    assert_eq!(env.ntl(&["test"]).json["error"], "RECOVERY");
    assert_eq!(env.ntl(&["resume"]).json["error"], "RECOVERY");
    let back = env.ntl(&["resume", "--rollback"]).json;
    assert_eq!(back["recovery"], "rolled_back");
    assert_eq!(fs::read(tree.join("calc.py")).unwrap(), fs::read(env.repo.join("calc.py")).unwrap());
    let mut again = response.clone();
    again["generation"] = back["generation"].clone();
    assert_eq!(env.apply(&again).json["status"], "DONE");
}

#[test]
fn crash_recovery_refuses_to_guess_about_foreign_edits() {
    let env = Env::ready(&[]);
    fs::write(env.repo.join("other.py"), "x = 1\n").unwrap();
    env.commit();
    let task = env.pack();
    let response =
        env.response(&task, json!([env.change("calc.py", FIX), env.change("other.py", "@@ -1 +1 @@\n-x = 1\n+x = 2\n")]));
    let file = env.dir.join("response.json");
    fs::write(&file, response.to_string()).unwrap();
    env.command(&["apply", file.to_str().unwrap()]).env("NTL_FAULT", "after-first-write").output().unwrap();
    fs::write(env.worktree().join("calc.py"), "mine\n").unwrap();
    assert_eq!(env.ntl(&["resume", "--rollback"]).json["error"], "CONFLICT");
    assert_eq!(fs::read_to_string(env.worktree().join("calc.py")).unwrap(), "mine\n");
}

#[test]
fn files_keep_their_mode_and_state_stays_private() {
    let env = Env::ready(&[]);
    fs::set_permissions(env.repo.join("calc.py"), fs::Permissions::from_mode(0o755)).unwrap();
    env.commit();
    let task = env.pack();
    let new =
        json!({"path": "pkg/new.py", "old_sha256": null, "diff": "--- /dev/null\n+++ b/pkg/new.py\n@@ -0,0 +1 @@\n+y = 1\n"});
    assert_eq!(env.apply(&env.response(&task, json!([env.change("calc.py", FIX), new]))).json["status"], "DONE");
    assert_eq!(fs::metadata(env.worktree().join("calc.py")).unwrap().mode() & 0o111, 0o111);
    let report = env.ntl(&["report"]).json;
    assert_eq!(report["changed_files"], json!(["calc.py", "pkg/new.py"]));
    let task_dir = env.dir.join("state/ntl/tasks").join(task["task_id"].as_str().unwrap());
    for entry in fs::read_dir(&task_dir).unwrap().flatten().filter(|e| e.path().is_file()) {
        assert_eq!(entry.metadata().unwrap().mode() & 0o777, 0o600, "{:?}", entry.path());
    }
    assert_eq!(fs::metadata(&task_dir).unwrap().mode() & 0o777, 0o700);
    let log = fs::read_to_string(task_dir.join("events.jsonl")).unwrap();
    assert!(!log.contains("return a") && !log.contains("sửa calc"));
}

#[test]
fn only_trusted_repositories_with_a_commit_are_accepted() {
    let env = Env::new();
    assert_eq!(env.ntl(&["pack", "--yes", "calc.py"]).json["error"], "NOT_TRUSTED");
    let empty = env.dir.join("empty");
    fs::create_dir(&empty).unwrap();
    assert_eq!(env.ntl(&["--root", empty.to_str().unwrap(), "init"]).json["error"], "NO_GIT");
    assert_eq!(env.ntl(&["init"]).code, 0);
    let ask = env.ntl(&["pack", "sửa calc.py"]);
    assert_eq!((ask.code, ask.json["error"].as_str()), (3, Some("NEEDS_CONFIRM")));
    assert!(ask.json["message"].as_str().unwrap().contains("calc.py"));
}

#[test]
fn install_is_idempotent_and_uninstall_keeps_foreign_and_edited_files() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let env = Env::new();
    fs::set_permissions(&env.dir, fs::Permissions::from_mode(0o700)).unwrap();
    let opencode = env.dir.join("config/opencode");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(opencode.join("plugins")).unwrap();
    let config = "{\n  // của tôi\n  \"plugins\": [\"other\"],\n}\n";
    fs::write(opencode.join("opencode.jsonc"), config).unwrap();
    fs::write(opencode.join("plugins/other.ts"), "export default {}").unwrap();
    let plugin = opencode.join("plugins/ntl-web/tui.tsx");

    assert_eq!(env.ntl(&["install", "--dry-run"]).json["files"][1]["action"], "create");
    assert!(!plugin.exists());
    assert_eq!(env.ntl(&["install"]).code, 0);
    assert!(!fs::read_to_string(&plugin).unwrap().contains("__NTL_BIN__"));
    let again = env.ntl(&["install"]).json;
    assert!(again["files"].as_array().unwrap().iter().all(|f| f["action"] == "unchanged"));

    fs::write(&plugin, "edited").unwrap();
    assert_eq!(env.ntl(&["install"]).json["error"], "CONFLICT");
    let out = env.ntl(&["uninstall"]).json;
    assert!(out["files"].as_array().unwrap().iter().any(|f| f["action"] == "keep_modified"));
    assert_eq!(fs::read_to_string(&plugin).unwrap(), "edited");
    assert!(!env.dir.join("home/.local/bin/ntl").exists());
    fs::remove_file(&plugin).unwrap();

    assert_eq!(env.ntl(&["install"]).code, 0);
    env.ntl(&["init"]);
    assert_eq!(env.ntl(&["uninstall", "--purge"]).code, 0);
    assert!(!plugin.exists() && !env.dir.join("state/ntl").exists());
    assert_eq!(fs::read_to_string(opencode.join("opencode.jsonc")).unwrap(), config);
    assert!(opencode.join("plugins/other.ts").exists());
}

#[test]
fn shipped_examples_behave_as_documented() {
    let env = Env::ready(&[]);
    let example = |name: &str| fs::read_to_string(format!("{}/examples/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    // Well formed, so it gets as far as looking up a task that does not exist.
    assert_eq!(env.apply_text(&example("response.valid.json"), &[]).json["error"], "STATE");
    for name in ["response.rejected-unknown-field.json", "response.rejected-version.json"] {
        assert_eq!(env.apply_text(&example(name), &[]).json["error"], "SCHEMA", "{name}");
    }
}
