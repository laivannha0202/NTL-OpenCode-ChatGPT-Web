//! The real `ntl web-host` in a network of its own, beside a script that sends what OpenCode sends. ChatGPT is a test client on
//! the MCP side.
#![allow(dead_code)]
use crate::common::{Env, Mcp, sha};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const MIB: usize = 1024 * 1024;
pub const MOCK: &[&str] = &["mcp", "serve", "--web", "--mock"];

/// Sends each request of `plan.json` in turn and writes what comes back, as it comes, to `out-<n>`.
pub const OPENCODE: &str = r#"
import http.client, json, os, pathlib, socket, sys, threading, time
here = pathlib.Path(sys.argv[1])
settings = json.loads(os.environ["OPENCODE_CONFIG_CONTENT"])["providers"]["ntl-web"]["settings"]
port = int(settings["baseURL"].split(":")[2].split("/")[0])
for n, ask in enumerate(json.loads((here / "plan.json").read_text())):
    if ask.get("pause"):
        while not (here / ask["pause"]).exists(): time.sleep(.02)
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    head = {"Authorization": "Bearer " + settings["apiKey"], "x-opencode-session": ask["session"]}
    if ask["trace"]: head["traceparent"] = "00-" + ask["trace"] + "-0123456789abcdef-01"
    body = {"model": ask["model"], "tools": [{}], "messages": ask["messages"]}
    c.request("POST", "/v1/chat/completions", json.dumps(body), head)
    if ask.get("esc"):
        def esc(line=c.sock, file=here / ask["esc"]):
            while not file.exists(): time.sleep(.02)
            line.shutdown(socket.SHUT_RDWR)
        threading.Thread(target=esc, daemon=True).start()
    r = c.getresponse()
    with open(here / f"out-{n}", "w") as out:
        out.write(f"{r.status}\n")
        while chunk := r.readline():
            line = chunk.decode()
            if line.startswith("data: {"):
                line = json.loads(line[6:])["choices"][0]["delta"].get("content", "")
            out.write(line); out.flush()
"#;

pub struct Web {
    pub env: Env,
    pub runs: std::cell::Cell<u32>,
}

pub struct Host {
    pub child: Child,
    pub dir: PathBuf,
}

impl Host {
    pub fn exit(mut self) -> i32 {
        self.child.wait().unwrap().code().unwrap_or(-1)
    }

    pub fn out(&self, n: usize) -> String {
        fs::read_to_string(self.dir.join(format!("out-{n}"))).unwrap_or_default()
    }

    pub fn wait(&self, n: usize, needle: &str) -> String {
        until(needle, || Some(self.out(n)).filter(|t| t.contains(needle)))
    }

    pub fn go(&self, name: &str) {
        fs::write(self.dir.join(name), "").unwrap();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < end, "never came: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub fn text(said: &str) -> Value {
    json!([{"type": "text", "text": said}])
}

/// A user message with files of its own.
pub fn with(said: &str, files: &[Vec<u8>]) -> Value {
    use base64::Engine;
    let mut parts = vec![json!({"type": "text", "text": said})];
    parts.extend(files.iter().map(|f| {
        let data = base64::prelude::BASE64_STANDARD.encode(f);
        json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{data}")}})
    }));
    json!(parts)
}

pub fn ask(session: &str, trace: char, content: Value) -> Value {
    json!({"session": session, "model": "auto", "trace": trace.to_string().repeat(32), "messages": [{"role": "user", "content": content}]})
}

/// A picture of `size` bytes exactly. Decoders stop at the end mark; the user's file is still that big.
pub fn png(size: usize) -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(8, 8).write_to(&mut out, image::ImageFormat::Png).unwrap();
    let mut out = out.into_inner();
    assert!(out.len() <= size);
    out.resize(size, 0);
    out
}

impl Web {
    pub fn new() -> Self {
        let env = Env::ready(&["--write", "auto"]);
        let web = Self { env, runs: std::cell::Cell::new(0) };
        let file = web.env.dir.join(format!("config/ntl/projects/{}.json", web.workspace()));
        let mut project: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        project["share_acknowledged"] = json!(true);
        fs::write(file, project.to_string()).unwrap();
        fs::write(web.env.dir.join("opencode.py"), OPENCODE).unwrap();
        web
    }

    pub fn workspace(&self) -> String {
        sha(fs::canonicalize(&self.env.repo).unwrap().to_str().unwrap().as_bytes())[..16].into()
    }

    pub fn host(&self, plan: Value, vars: &[(&str, &str)]) -> Host {
        self.runs.set(self.runs.get() + 1);
        let dir = self.env.dir.join(format!("run-{}", self.runs.get()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("plan.json"), plan.to_string()).unwrap();
        let ntl = self.env.command(&["web-host", "--", "python3"]);
        let mut c = Command::new("bwrap");
        c.args(["--unshare-net", "--die-with-parent", "--dev-bind", "/", "/", "--"]).arg(ntl.get_program()).args(ntl.get_args());
        c.arg(self.env.dir.join("opencode.py")).arg(&dir).current_dir(&self.env.repo);
        for (key, value) in ntl.get_envs() {
            c.env(key, value.unwrap());
        }
        let config = json!({"providers": {"ntl-web": {"models": {"auto": {}, "think": {}}, "settings": {}}}});
        c.env("OPENCODE_CONFIG_CONTENT", config.to_string()).envs(vars.iter().copied());
        let child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        Host { child, dir }
    }

    pub fn attach(&self, session: &str, args: &[&str]) -> Value {
        self.env.ntl(&[&["attach", "--session", session], args].concat()).json
    }

    pub fn put(&self, session: &str, name: &str, bytes: &[u8]) -> Value {
        let path = self.env.dir.join(name);
        fs::write(&path, bytes).unwrap();
        let out = self.attach(session, &["add", path.to_str().unwrap()]);
        assert!(out["added"].is_array(), "{out}");
        out["added"][0].clone()
    }

    pub fn tray(&self, session: &str) -> Vec<Value> {
        self.attach(session, &["list"])["items"].as_array().unwrap().iter().map(|i| i["id"].clone()).collect()
    }

    pub fn links(&self) -> Vec<Value> {
        let dirs = fs::read_dir(self.env.dir.join("state/ntl/relay")).into_iter().flatten().flatten();
        dirs.filter_map(|d| serde_json::from_slice(&fs::read(d.path().join("link.json")).ok()?).ok()).collect()
    }

    pub fn turn(&self, session: &str) -> Value {
        let mut turn = self.links().into_iter().find(|l| l["session"] == session).map_or(Value::Null, |l| l["turn"].clone());
        // States that 0.6.0 does not know stand beside the ones it does.
        if turn["ended"].is_string() {
            assert!(["ANSWERED", "CANCELLED"].contains(&turn["state"].as_str().unwrap()));
            turn["state"] = turn["ended"].take();
        }
        turn
    }

    pub fn queued(&self, session: &str) -> Value {
        until("a queued turn", || Some(self.turn(session)).filter(|t| t["state"] == "QUEUED"))
    }

    pub fn tasks(&self) -> usize {
        fs::read_dir(self.env.dir.join("state/ntl/tasks")).map_or(0, Iterator::count)
    }

    /// Opens the card of a session with the code its host offers.
    pub fn pair(&self, mcp: &mut Mcp, session: &str) -> String {
        let code = until("a code", || {
            self.links().into_iter().find(|l| l["session"] == session)?["invite"].as_str().map(str::to_string)
        });
        let reply = mcp.request("tools/call", json!({"name": "open_relay", "arguments": {"code": code}}));
        reply["result"]["_meta"]["ntl/card"].as_str().unwrap_or_else(|| panic!("{reply}")).into()
    }
}

/// What the chat got: the message, its task token and its turn token.
pub fn receive(mcp: &mut Mcp, card: &str) -> (String, String, String) {
    let turn =
        until("a message", || Some(mcp.call("relay_next", json!({"card": card})).unwrap()).filter(|t| t["text"].is_string()));
    let sent = json!({"card": card, "turn_id": turn["turn_id"], "outcome": "accepted"});
    assert_eq!(mcp.call("relay_sent", sent).unwrap()["open"], true);
    let text = turn["text"].as_str().unwrap().to_string();
    let word = |mark: &str| text.split_once(mark).unwrap().1.split_whitespace().next().unwrap().to_string();
    let (task, token) = (word("task_token: "), word("với turn_token "));
    (text, task, token)
}

pub fn reply(mcp: &mut Mcp, token: &str, text: &str) -> Result<Value, String> {
    mcp.call("submit_reply", json!({"turn_token": token, "text": text}))
}

/// The attachment ids a message names, in its order.
pub fn named(message: &str) -> Vec<String> {
    message
        .split("attachment_id ")
        .skip(1)
        .filter_map(|p| p.split_once(':'))
        .map(|(id, _)| id.to_string())
        .filter(|id| id.starts_with("att_"))
        .collect()
}
