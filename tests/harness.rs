//! Offline fixtures with independent oracles. The MCP client stands in for the model; this does not grade ChatGPT.
mod common;
use common::{Env, FIX, Mcp, token};
use serde_json::{Value, json};
use std::fs;

fn pack(env: &Env, request: &str) -> Value {
    let out = env.ntl(&["pack", "--yes", "--channel", "web-mcp", request]);
    assert_eq!(out.code, 0, "{}", out.json);
    out.json
}

fn apply(mcp: &mut Mcp, t: &str, round: u32, files: &[(&str, &str)]) -> Value {
    let changes: Vec<Value> = files
        .iter()
        .map(|(path, diff)| {
            let old = match mcp.call("read_slice", json!({"task_token": t, "path": path})) {
                Ok(file) => file["sha256"].clone(),
                Err(code) if code == "NOT_FOUND" => Value::Null,
                Err(code) => panic!("{path}: {code}"),
            };
            json!({"path": path, "old_sha256": old, "diff": diff})
        })
        .collect();
    let proposed = mcp
        .call(
            "propose_patch",
            json!({"task_token": t, "request_id": format!("p{round}"), "summary": "bản vá mồi", "changes": changes}),
        )
        .unwrap();
    mcp.call(
        "apply_approved_patch",
        json!({"task_token": t, "request_id": format!("a{round}"), "patch_sha256": proposed["patch_sha256"]}),
    )
    .unwrap();
    proposed["patch_sha256"].clone()
}

fn test(mcp: &mut Mcp, t: &str, id: &str, round: u32) -> Value {
    mcp.call("run_named_test", json!({"task_token": t, "request_id": format!("{id}-{round}"), "test_id": id})).unwrap()
}

#[test]
fn synthetic_self_repair_uses_real_failing_output_and_keeps_regression_green() {
    let env = Env::new();
    let source = "def page(rows, selected, offset, size):\n    filtered = [row for row in rows if row[0] == selected]\n    return rows[offset:offset + size]\n";
    fs::write(env.repo.join("paging.py"), source).unwrap();
    // Freeze both oracles before the run. Test paths cannot be modified by the model.
    let oracle = "from paging import page\nrows = [('B', 30), ('A', 1), ('A', 2), ('B', 40), ('A', 3)]\nactual = page(rows, 'A', 2, 2)\nassert actual, 'trang cuối bị loại do còn một bản ghi'\nassert actual == [('A', 3)], 'lọc trước khi cắt trang'\n";
    let regression = "from paging import page\nassert page([('A', 1), ('A', 2), ('A', 3)], 'A', 0, 2) == [('A', 1), ('A', 2)]\n";
    fs::write(env.repo.join("tests/page_oracle.py"), oracle).unwrap();
    fs::write(env.repo.join("tests/page_regression.py"), regression).unwrap();
    env.commit();
    let result = env.ntl(&[
        "init",
        "--write",
        "auto",
        "--test",
        "oracle=python3 -m tests.page_oracle",
        "--test",
        "regression=python3 -m tests.page_regression",
    ]);
    assert_eq!(result.code, 0, "{}", result.json);
    let request = pack(&env, "Lọc trước khi phân trang, giữ cả trang cuối có 1 bản ghi.");
    let t = token(&request);
    let mut mcp = Mcp::start(&env);
    let red = test(&mut mcp, &t, "oracle", 0);
    assert_eq!(red["exit_code"], 1);
    assert!(red["output"].as_str().unwrap().contains("AssertionError: lọc trước khi cắt trang"), "{red}");
    assert_eq!(test(&mut mcp, &t, "regression", 0)["outcome"], "passed");
    // Inject a defective first patch only in the simulated model. The runner and both tests are real and unchanged.
    let first = apply(
        &mut mcp,
        &t,
        1,
        &[(
            "paging.py",
            "@@ -1,3 +1,3 @@\n def page(rows, selected, offset, size):\n     filtered = [row for row in rows if row[0] == selected]\n-    return rows[offset:offset + size]\n+    return filtered[offset:offset + size] if len(filtered) >= offset + size else []\n",
        )],
    );
    let feedback = test(&mut mcp, &t, "oracle", 1);
    assert_eq!(feedback["outcome"], "failed");
    assert_eq!(feedback["task_status"], "RUNNING", "{feedback}");
    assert!(feedback["output"].as_str().unwrap().contains("AssertionError: trang cuối bị loại do còn một bản ghi"));
    let second = apply(
        &mut mcp,
        &t,
        2,
        &[(
            "paging.py",
            "@@ -1,3 +1,3 @@\n def page(rows, selected, offset, size):\n     filtered = [row for row in rows if row[0] == selected]\n-    return filtered[offset:offset + size] if len(filtered) >= offset + size else []\n+    return filtered[offset:offset + size]\n",
        )],
    );
    assert_ne!(first, second);
    assert_eq!(test(&mut mcp, &t, "oracle", 2)["outcome"], "passed");
    assert_eq!(test(&mut mcp, &t, "regression", 2)["task_status"], "DONE");
    let report = env.ntl(&["report"]).json;
    assert_eq!(report["task_id"], request["task_id"]);
    assert_eq!(report["rounds"], 2);
    assert_eq!(report["patch_in"], "WORKTREE");
    assert_eq!(fs::read_to_string(env.repo.join("paging.py")).unwrap(), source);
    assert_eq!(fs::read_to_string(env.worktree().join("tests/page_oracle.py")).unwrap(), oracle);
    assert_eq!(fs::read_to_string(env.worktree().join("tests/page_regression.py")).unwrap(), regression);
    mcp.close();
}

#[test]
fn take_conflicts_with_staged_and_untracked_paths_and_rolls_back_after_a_crash() {
    let env = Env::ready(&["--write", "auto"]);
    let request = pack(&env, "Sửa calc.py và thêm ghi chú");
    let t = token(&request);
    let mut mcp = Mcp::start(&env);
    apply(&mut mcp, &t, 1, &[("calc.py", FIX), ("notes.txt", "@@ -0,0 +1 @@\n+đã sửa\n")]);
    assert_eq!(test(&mut mcp, &t, "unit", 1)["task_status"], "DONE");
    let report = env.ntl(&["report"]).json;
    let hash = report["diff_sha256"].as_str().unwrap();
    let calc = env.repo.join("calc.py");
    let note = env.repo.join("notes.txt");
    let baseline = fs::read_to_string(&calc).unwrap();
    fs::write(&calc, format!("{baseline}# chỉ có trong chỉ mục\n")).unwrap();
    env.git(&["add", "calc.py"]);
    fs::write(&calc, &baseline).unwrap();
    let args = ["take", "--yes", "--sha", hash];
    assert_eq!(env.ntl(&args).json["error"], "CONFLICT");
    assert!(env.git(&["show", ":calc.py"]).ends_with("# chỉ có trong chỉ mục\n"));
    env.git(&["restore", "--staged", "--", "calc.py"]);
    fs::write(&note, "của người dùng\n").unwrap();
    assert_eq!(env.ntl(&args).json["error"], "CONFLICT");
    assert_eq!(fs::read_to_string(&note).unwrap(), "của người dùng\n");
    fs::remove_file(&note).unwrap();
    let interrupted = env.command(&args).env("NTL_FAULT", "take-after-write").output().unwrap();
    assert_eq!(interrupted.status.code(), Some(86));
    assert!(fs::read_to_string(&calc).unwrap().contains("return a + b\n"));
    assert!(!note.exists());
    assert_eq!(env.ntl(&args).json["error"], "RECOVERY");
    assert_eq!(fs::read_to_string(&calc).unwrap(), baseline);
    assert!(!note.exists());
    assert_eq!(env.ntl(&args).json["taken"], true);
    assert_eq!(env.git(&["show", ":calc.py"]), baseline, "take does not stage files");
    assert_eq!(fs::read_to_string(&note).unwrap(), "đã sửa\n");
    mcp.close();
}

#[test]
fn read_only_flow_and_review_use_source_without_writing_or_running_commands() {
    let env = Env::ready(&["--write", "auto"]);
    let request = pack(&env, "Giải thích luồng add và review chỉ đọc");
    let t = token(&request);
    let mut mcp = Mcp::start(&env);
    let result = mcp.call("find_symbol", json!({"task_token": t, "name": "add"})).unwrap();
    let def = &result["definitions"][0];
    assert_eq!(def["path"], "calc.py");
    let text = mcp
        .call("read_slice", json!({"task_token": t, "path": def["path"], "start_line": def["line"], "line_count": 3}))
        .unwrap();
    assert_eq!(text["text"].as_str().unwrap().lines().last(), Some("    return a + abs(b)"));
    let report = env.ntl(&["report"]).json;
    assert_eq!(report["diff"], "");
    assert_eq!((report["before"].as_array().unwrap().len(), report["after"].as_array().unwrap().len()), (0, 0));
    mcp.close();
}
