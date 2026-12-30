//! `ntl probe`: a disposable repository for finding out what a real ChatGPT chat can do through MCP.
//!
//! The value in `bait.txt` exists nowhere else, so a proposal that quotes it proves the caller read the file through
//! `read_slice`. It does not prove who the caller was.
use crate::config::{Paths, Project, parse_test};
use crate::patch::Root;
use crate::session::{Channel, StartOptions, Store};
use crate::util::{Res, err, git, io, private_dir, random_hex, sha256};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const FILES: &[(&str, &str)] = &[
    ("README.md", include_str!("../fixtures/sum/README.md")),
    ("calc.py", include_str!("../fixtures/sum/calc.py")),
    ("tests/test_calc.py", include_str!("../fixtures/sum/tests/test_calc.py")),
];

const REQUEST: &str = "Gọi ping với nonce tùy ý. Đọc bait.txt bằng read_slice. Chạy test unit để thấy lỗi, sửa hàm cộng trong calc.py, \
     không sửa test. Trong propose_patch, chép nguyên văn giá trị ở bait.txt vào summary. Sau khi áp dụng, chạy lại test unit, gọi git_diff, \
     rồi báo kết quả thật.";

fn root(paths: &Paths) -> PathBuf {
    paths.state.join("probe/repo")
}

pub fn start(paths: &Paths) -> Res<Value> {
    let root = root(paths);
    if root.exists() {
        // Only ever our own directory. Tasks left from an earlier probe lose their worktrees with it.
        if let Ok(project) = Project::find(paths, &root) {
            let store = Store { paths, project };
            for task in store.tasks() {
                let _ = store.cancel(Some(&task.task_id), None);
                let _ = git(&root, &["worktree", "remove", "--force", &task.worktree.to_string_lossy()]);
                fs::remove_dir_all(store.dir(&task.task_id)).map_err(io("probe task"))?;
            }
        }
        fs::remove_dir_all(&root).map_err(io(root.display()))?;
    }
    private_dir(&root.join("tests"))?;
    for (path, text) in FILES {
        fs::write(root.join(path), text).map_err(io(path))?;
    }
    fs::write(root.join("bait.txt"), format!("bait-{}\n", random_hex(8)?)).map_err(io("bait.txt"))?;
    git(&root, &["init", "-q", "-b", "main"])?;
    git(&root, &["add", "-A"])?;
    git(&root, &["-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "commit", "-qm", "probe"])?;
    let mut project = Project::new(root.clone());
    project.tests.push(parse_test("unit=python3 -m unittest discover -s tests -v")?);
    project.save(paths)?;
    let mut store = Store { paths, project };
    let task = store.start(StartOptions {
        request: REQUEST.into(),
        channel: Channel::WebMcp,
        mode: None,
        files: vec![],
        confirmed: true,
        oc_session: None,
        rpc_request: None,
    })?;
    let exe = std::env::current_exe().map_err(io("current_exe"))?;
    Ok(json!({
        "root": root, "packet": task["packet"], "task_id": task["task_id"],
        "mcp_command": format!("\"{}\" --root \"{}\" mcp serve", exe.display(), root.display()),
        "next": "nối tunnel với mcp_command, dán packet vào ChatGPT, duyệt hash bằng: ntl --root <root> approve <hash>, rồi: ntl probe check",
    }))
}

pub fn check(paths: &Paths) -> Res<Value> {
    let root = root(paths);
    if !root.exists() {
        return err("STATE", "chưa có repo mồi. Chạy: ntl probe start");
    }
    let store = Store { paths, project: Project::find(paths, &root)? };
    let task = store.pick(None, None)?;
    let bait = fs::read_to_string(root.join("bait.txt")).map_err(io("bait.txt"))?;
    let log = fs::read_to_string(store.dir(&task.task_id).join("events.jsonl")).map_err(io("events.jsonl"))?;
    let calls: Vec<Value> = log
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["event"] == "call" && e["detail"]["result"] == "OK")
        .collect();
    let called = |tool: &str| calls.iter().any(|c| c["detail"]["tool"] == tool);
    let empty = sha256(b"");
    let passed =
        |red: bool| task.runs.iter().any(|r| (r.tree == empty) == red && (r.outcome == crate::runner::Outcome::Passed) != red);
    let intact = |path: &str| {
        let read = |dir: &std::path::Path| Root::open(dir).and_then(|r| r.read(path)).map(|(bytes, _)| bytes).ok();
        read(&root) == read(&task.worktree)
    };
    let steps = [
        ("tool_read", calls.iter().any(|c| c["detail"]["tool"] == "read_slice" && c["detail"]["path"] == "bait.txt")),
        ("bait_returned", task.proposals.values().any(|p| p.summary.contains(bait.trim()))),
        ("test_red_before", passed(true)),
        ("tool_write", task.proposals.values().any(|p| p.applied)),
        ("test_green_after", passed(false)),
        ("tests_untouched", intact("tests/test_calc.py")),
        ("result_return", called("git_diff")),
    ];
    let complete = steps.iter().all(|(_, ok)| *ok);
    let clients: std::collections::BTreeSet<&str> = calls.iter().filter_map(|c| c["detail"]["client"].as_str()).collect();
    Ok(json!({
        "task_id": task.task_id, "status": task.status, "complete": complete,
        "steps": steps.iter().map(|(id, ok)| json!({"id": id, "result": if *ok { "PASS" } else { "UNKNOWN" }})).collect::<Vec<_>>(),
        "client_self_declared": clients,
        "origin": "UNKNOWN. ntl không biết ai gọi. Nếu chính bạn thấy ChatGPT Free gọi: ntl doctor --live --attest-free",
        "waiting_approval": task.proposals.iter().filter(|(_, p)| !p.approved).map(|(h, _)| h).collect::<Vec<_>>(),
    }))
}
