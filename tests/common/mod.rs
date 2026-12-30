#![allow(dead_code)]
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

pub const FIX: &str =
    "@@ -4,3 +4,3 @@\n def add(a, b):\n     \"\"\"Trả về a + b.\"\"\"\n-    return a + abs(b)\n+    return a + b\n";

pub struct Env {
    pub dir: PathBuf,
    pub repo: PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub struct Out {
    pub code: i32,
    pub json: Value,
}

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Env {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("ntl-it-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir).unwrap();
        let repo = dir.join("repo");
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/fixture.sh");
        assert!(Command::new(script).arg(&repo).status().unwrap().success());
        Self { dir, repo }
    }

    /// A repo with the fixture's real test allowlisted.
    pub fn ready(extra: &[&str]) -> Self {
        let env = Self::new();
        let mut args = vec!["init", "--test", "unit=python3 -m unittest discover -s tests -v"];
        args.extend(extra);
        assert_eq!(env.ntl(&args).code, 0);
        env
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ntl"));
        c.arg("--json").args(args).current_dir(&self.repo).stdin(Stdio::null());
        c.env("HOME", self.dir.join("home")).env("NTL_CLOCK", self.dir.join("clock"));
        for (k, d) in
            [("XDG_CONFIG_HOME", "config"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache"), ("XDG_DATA_HOME", "data")]
        {
            c.env(k, self.dir.join(d));
        }
        c
    }

    pub fn ntl(&self, args: &[&str]) -> Out {
        parse(self.command(args).output().unwrap())
    }

    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    pub fn commit(&self) {
        self.git(&["add", "-Af"]);
        self.git(&["commit", "-qm", "more"]);
    }

    pub fn pack(&self) -> Value {
        let out = self.ntl(&["pack", "--yes", "sửa calc.py"]);
        assert_eq!(out.code, 0, "{}", out.json);
        out.json
    }

    pub fn response(&self, task: &Value, changes: Value) -> Value {
        json!({"schema_version": 1, "task_id": task["task_id"], "base_sha": task["base_sha"], "generation": task["generation"],
            "changes": changes, "tests": ["unit"], "summary": "s"})
    }

    pub fn change(&self, path: &str, diff: &str) -> Value {
        json!({"path": path, "old_sha256": fs::read(self.repo.join(path)).ok().map(|b| sha(&b)), "diff": diff})
    }

    pub fn apply(&self, response: &Value) -> Out {
        self.apply_text(&response.to_string(), &[])
    }

    pub fn apply_text(&self, text: &str, extra: &[&str]) -> Out {
        let file = self.dir.join("response.json");
        fs::write(&file, text).unwrap();
        let mut args = vec!["apply", file.to_str().unwrap()];
        args.extend(extra);
        self.ntl(&args)
    }

    pub fn worktree(&self) -> PathBuf {
        PathBuf::from(self.ntl(&["status"]).json["worktree"].as_str().unwrap())
    }
}

pub fn parse(out: Output) -> Out {
    let json = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!("not JSON: {} {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    });
    Out { code: out.status.code().unwrap_or(-1), json }
}

/// A real MCP client over the binary's stdio.
pub struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    id: u32,
}

impl Mcp {
    /// Marked as a test client, so nothing it does can pass for ChatGPT.
    pub fn start(env: &Env) -> Self {
        Self::with(env, &["mcp", "serve", "--mock"], "it")
    }

    pub fn with(env: &Env, args: &[&str], client: &str) -> Self {
        let mut child = env.command(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut mcp = Self { stdin: child.stdin.take(), stdout: BufReader::new(child.stdout.take().unwrap()), child, id: 0 };
        let info = mcp.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": client, "version": "1"}}),
        );
        assert_eq!(info["result"]["serverInfo"]["name"], "ntl");
        mcp.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        mcp
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        // Every stdout line must be protocol.
        let reply: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("stdout is not JSON-RPC: {line:?}"));
        assert_eq!(reply["id"], self.id);
        reply
    }

    /// Ok(structured result) or Err(error code).
    pub fn call(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        let result = self.request("tools/call", json!({"name": name, "arguments": arguments}))["result"].clone();
        let body = result["structuredContent"].clone();
        if result["isError"] == true { Err(body["error"].as_str().unwrap().to_string()) } else { Ok(body) }
    }

    pub fn close(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }

    pub fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

pub fn nonce(pack: &Value) -> String {
    let text = fs::read_to_string(pack["packet"].as_str().unwrap()).unwrap();
    let rest = &text[text.find("ntl-").unwrap()..];
    rest[..28].to_string()
}

/// Every step of a run, in order, with the write policy `auto`.
pub fn chain(mcp: &mut Mcp, env: &Env, pack: &Value) {
    let t = token(pack);
    mcp.call("ping", json!({"nonce": nonce(pack)})).unwrap();
    mcp.call("read_slice", json!({"task_token": t, "path": "calc.py"})).unwrap();
    let change = json!({"task_token": t, "request_id": "p", "summary": "s", "changes": [env.change("calc.py", FIX)]});
    let patch = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
    mcp.call("apply_approved_patch", json!({"task_token": t, "request_id": "a", "patch_sha256": patch})).unwrap();
    mcp.call("run_named_test", json!({"task_token": t, "request_id": "t", "test_id": "unit"})).unwrap();
    mcp.call("git_diff", json!({"task_token": t})).unwrap();
}

pub fn token(pack: &Value) -> String {
    let text = fs::read_to_string(pack["packet"].as_str().unwrap()).unwrap();
    text.lines().find_map(|l| l.strip_prefix("task_token: ")).unwrap().to_string()
}
