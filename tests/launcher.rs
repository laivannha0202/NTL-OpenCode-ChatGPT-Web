mod common;
use common::{Env, Mcp, token};
use serde_json::json;
use std::io::Write;
use std::process::Stdio;

#[test]
fn revoke_stops_an_admitted_reader_and_hides_the_project_from_desktop() {
    let env = Env::ready(&[]);
    let desktop = || env.ntl(&["go", "--desktop", "--dry-run"]);
    assert_eq!(desktop().json["error"], "NOT_TRUSTED");
    let task = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "đọc calc.py"]);
    let t = token(&task.json);
    let mut mcp = Mcp::start(&env);
    let request = json!({"task_token": t, "path":"calc.py", "start_line":4, "line_count":1});
    assert_eq!(mcp.call("read_slice", request.clone()).unwrap()["text"], "def add(a, b):\n");
    let mut child = env
        .command(&["go", "auto", "--desktop", "--dry-run"])
        .current_dir(&env.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"1\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("phiên auto mới"));
    assert_eq!(env.ntl(&["revoke"]).json["cancelled"], 1);
    assert_eq!(mcp.call("read_slice", request), Err("UNAUTHORIZED".into()));
    assert_eq!(desktop().json["error"], "NOT_TRUSTED");
    assert_eq!(env.ntl(&["revoke"]).json["cancelled"], 0);
    assert_eq!(env.ntl(&["pack", "--channel", "web-mcp", "xem lại"]).json["error"], "NEEDS_CONFIRM");
}
