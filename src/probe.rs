//! `ntl probe`: a disposable repository for finding out what a real ChatGPT chat can do through MCP.
//!
//! The value in `bait.txt` exists nowhere else, so a proposal that quotes it proves the caller read the file through
//! `read_slice`. It does not prove who the caller was.
use crate::config::{Paths, Project, parse_test};
use crate::evidence;
use crate::patch::Root;
use crate::session::{Channel, StartOptions, Store};
use crate::util::{Res, err, git, io, private_dir, random_hex};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const FILES: &[(&str, &str)] = &[
    ("README.md", include_str!("../fixtures/sum/README.md")),
    ("calc.py", include_str!("../fixtures/sum/calc.py")),
    ("tests/test_calc.py", include_str!("../fixtures/sum/tests/test_calc.py")),
];

const REQUEST: &str = "Đọc bait.txt bằng read_slice. Chạy test unit để thấy lỗi, sửa hàm cộng trong calc.py, \
     không sửa test. Trong propose_patch, chép nguyên văn giá trị ở bait.txt vào summary. Sau khi áp dụng, chạy lại test unit, gọi git_diff, \
     rồi báo kết quả thật.";

pub fn root(paths: &Paths) -> PathBuf {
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
    // Trust is keyed by the real path, which differs when the state directory is reached through a symlink.
    let root = fs::canonicalize(&root).map_err(io(root.display()))?;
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
        "run_id": evidence::of_task(paths, task["task_id"].as_str().unwrap_or("")).map(|r| r["run_id"].clone()),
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
    let run = evidence::of_task(paths, &task.task_id).unwrap_or_default();
    let test_file = |dir: &Path| Root::open(dir).and_then(|r| r.read("tests/test_calc.py")).map(|(bytes, _)| bytes).ok();
    let untouched = test_file(&root).is_some_and(|original| test_file(&task.worktree) == Some(original));
    let mut steps = run["steps"].as_array().cloned().unwrap_or_default();
    for (id, ok) in [("test_red_before", run["red_before"] == true), ("tests_untouched", untouched)] {
        steps.push(json!({"id": id, "result": if ok { "PASS" } else { "UNKNOWN" }}));
    }
    let open = matches!(run["state"].as_str(), Some("COMPLETE" | "ATTESTED"));
    Ok(json!({
        "task_id": task.task_id, "status": task.status, "run_id": run["run_id"], "state": run["state"],
        "reason": run["reason"], "expires_at": run["expires_at"], "origin": run["origin"],
        "complete": open && steps.iter().all(|s| s["result"] == "PASS"), "steps": steps,
        "client_self_declared": run["client_self_declared"], "next": run["next"],
        "waiting_approval": task.proposals.iter().filter(|(_, p)| !p.approved).map(|(h, _)| h).collect::<Vec<_>>(),
    }))
}

/// Withdraw the open run of the bait task: its evidence and any attestation stop counting at once.
pub fn revoke(paths: &Paths) -> Res<Value> {
    let root = root(paths);
    if !root.exists() {
        return err("STATE", "chưa có repo mồi. Chạy: ntl probe start");
    }
    let task = Store { paths, project: Project::find(paths, &root)? }.pick(None, None)?;
    Ok(json!({"task_id": task.task_id, "revoked": evidence::revoke(paths, &task.task_id, "người dùng thu hồi")?}))
}
