//! Which files a request sends, how much of them, and what can be asked for afterwards. The repository has known answers.
mod common;
use common::Env;
use serde_json::{Value, json};
use std::fs;

/// Rust, TypeScript and Python with look-alike names, a long file, and things that must stay here.
fn project() -> Env {
    let env = Env::ready(&[]);
    let mut long = String::from("// đầu tệp\n");
    for i in 0..3000 {
        long.push_str(&format!("pub fn filler_{i}() -> u32 {{ {i} }} // chú thích tiếng Việt 🙂\n"));
    }
    long.push_str("pub fn split_ledger(total: u32) -> u32 {\n    total / 0\n}\n");
    for (path, text) in [
        ("engine/Cargo.toml", "[package]\nname = \"engine\"\n"),
        ("engine/src/lib.rs", "mod ledger;\nmod money;\nmod unrelated;\npub mod long;\n"),
        ("engine/src/ledger.rs", "use crate::money::Money;\n\npub fn post_entry(m: Money) -> u32 {\n    m.cents\n}\n"),
        ("engine/src/money.rs", "pub struct Money {\n    pub cents: u32,\n}\n"),
        ("engine/src/unrelated.rs", "pub fn other() {}\n"),
        ("engine/src/long.rs", &long),
        ("engine/tests/ledger_test.rs", "#[test]\nfn posts() {}\n"),
        ("engine/tests/ledgers_archive_test.rs", "#[test]\nfn no() {}\n"),
        ("web/src/cart.ts", "import { price } from \"./price.js\"\nexport function cartTotal() { return price() }\n"),
        ("web/src/price.ts", "export const price = () => 1\n"),
        ("web/src/cart.test.ts", "import { cartTotal } from \"./cart\"\n"),
        ("web/src/page.tsx", "import { cartTotal } from \"./cart\"\nexport const Page = () => cartTotal()\n"),
        ("web/src/noise.ts", "// cartTotally unrelated\n"),
    ] {
        let path = env.repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    env.commit();
    env
}

fn preview(env: &Env, request: &str) -> Value {
    let out = env.ntl(&["pack", "--dry-run", request]);
    assert_eq!(out.code, 0, "{}", out.json);
    out.json
}

fn paths(preview: &Value) -> Vec<&str> {
    let mut paths: Vec<&str> = preview["selection"].as_array().unwrap().iter().map(|p| p["path"].as_str().unwrap()).collect();
    paths.sort();
    paths
}

#[test]
fn the_choice_matches_the_known_answers_and_says_why() {
    let env = project();
    for (request, want) in [
        // A named file: what it imports, its nearest test, who imports it.
        (
            "sửa engine/src/ledger.rs",
            &["README.md", "engine/src/ledger.rs", "engine/src/lib.rs", "engine/src/money.rs", "engine/tests/ledger_test.rs"][..],
        ),
        // Only a function name.
        (
            "Hàm cartTotal trả sai",
            &["README.md", "web/src/cart.test.ts", "web/src/cart.ts", "web/src/page.tsx", "web/src/price.ts"],
        ),
        // A compiler error with an absolute path adds the manifest.
        (
            "error[E0609]: no field\n  --> /build/x/engine/src/money.rs:2:9",
            &["README.md", "engine/Cargo.toml", "engine/src/ledger.rs", "engine/src/lib.rs", "engine/src/money.rs"],
        ),
    ] {
        let got = preview(&env, request);
        assert_eq!(paths(&got), want, "{request}: {got}");
        assert_eq!(got, preview(&env, request), "same input, same choice");
        assert!(got["selection"].as_array().unwrap().iter().all(|p| !p["reasons"].as_array().unwrap().is_empty()));
    }
    assert_eq!(env.ntl(&["status"]).json["error"], "STATE", "a preview creates no task");
    let vague = env.ntl(&["pack", "--yes", "làm cho nhanh hơn"]).json;
    assert!(vague["message"].as_str().unwrap().contains("--file"), "{vague}");
}

#[test]
fn a_long_file_is_sent_in_part_can_be_extended_and_still_patched() {
    let env = project();
    let out = env.ntl(&["pack", "--yes", "split_ledger chia cho 0"]);
    assert_eq!(out.code, 0, "{}", out.json);
    let task = out.json;
    let text = |r: &Value| fs::read_to_string(r["packet"].as_str().unwrap()).unwrap();
    let first = text(&task);
    assert!(first.len() < 40 * 1024 && first.contains("total / 0") && first.contains("filler_2999()"), "{}", first.len());
    assert!(!first.contains("filler_1500()") && first.contains("lines=2962-3004/3004") && first.contains("không gửi"), "{first}");

    // ChatGPT asks for another part: only that file is sent again, the turn stays the same.
    let more = env.ntl(&["more", "engine/src/long.rs:1500-1510"]).json;
    assert_eq!((&more["generation"], &more["task_id"]), (&task["generation"], &task["task_id"]), "{more}");
    let second = text(&more);
    assert!(second.contains("filler_1500()") && second.contains("lines=1500-1510,2962-3004/3004"), "{second}");
    assert!(second.contains("path=README.md") && second.contains("không đổi so với tin nhắn trước"));
    for (spec, code) in
        [("engine/src/long.rs:9-3", "SCHEMA"), (".env", "SECRET"), ("nope.rs", "NOT_FOUND"), ("web/src/*.ts:1-2", "SCHEMA")]
    {
        let refused = env.ntl(&["more", spec]).json;
        assert_eq!(refused["error"], code, "{spec}: {refused}");
    }

    // The hash is that of the whole file, so a patch against the excerpt applies, and a stale one does not.
    let diff = "@@ -3002,3 +3002,3 @@\n pub fn split_ledger(total: u32) -> u32 {\n-    total / 0\n+    total / 2\n }\n";
    let mut change = env.change("engine/src/long.rs", diff);
    let good = change["old_sha256"].clone();
    change["old_sha256"] = json!(common::sha(b"other"));
    assert_eq!(env.apply(&env.response(&task, json!([change]))).json["error"], "STALE");
    change["old_sha256"] = good;
    let applied = env.apply(&env.response(&task, json!([change]))).json;
    assert_eq!(applied["applied"], true, "{applied}");
    // The next packet follows the edit instead of falling back to the whole file.
    let next = fs::read_to_string(applied["next_packet"].as_str().unwrap()).unwrap();
    assert!(next.contains("total / 2") && next.len() < 40 * 1024, "{}", next.len());
}

#[test]
fn a_secret_is_refused_when_named_and_left_out_when_found() {
    let env = project();
    let key = format!("K = 'ghp_{}'\n", "a1B2".repeat(9));
    fs::write(env.repo.join("web/src/price.ts"), format!("export const price = () => 1\n// {key}")).unwrap();
    env.commit();
    let got = preview(&env, "sửa web/src/cart.ts");
    assert!(!paths(&got).contains(&"web/src/price.ts"));
    assert!(got["skipped"].as_array().unwrap().iter().any(|s| s["path"] == "web/src/price.ts"), "{got}");
    assert!(!got.to_string().contains("ghp_"));
    assert_eq!(env.ntl(&["pack", "--dry-run", "sửa web/src/price.ts"]).json["error"], "SECRET");
    // A tracked file that turned into a link is not followed.
    fs::remove_file(env.repo.join("web/src/price.ts")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", env.repo.join("web/src/price.ts")).unwrap();
    assert!(!paths(&preview(&env, "sửa web/src/cart.ts")).contains(&"web/src/price.ts"));
}

#[test]
fn a_task_keeps_its_commit_when_the_branch_changes_under_it() {
    let env = project();
    let task = env.pack();
    env.git(&["switch", "-qc", "khác"]);
    fs::write(env.repo.join("calc.py"), "def add(a, b):\n    return 0\n").unwrap();
    env.commit();
    let original = common::sha(env.git(&["show", "main:calc.py"]).as_bytes());
    let change = json!({"path": "calc.py", "old_sha256": original, "diff": common::FIX});
    assert_eq!(env.apply(&env.response(&task, json!([change]))).json["status"], "DONE");
    assert_eq!(fs::read_to_string(env.repo.join("calc.py")).unwrap(), "def add(a, b):\n    return 0\n");
}
