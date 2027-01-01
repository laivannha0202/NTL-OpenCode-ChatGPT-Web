//! `ntl dashboard` over real HTTP: who may call it, what it refuses, and what it never shows.
mod common;

use common::Env;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

struct Dash {
    env: Env,
    port: u16,
}

impl Drop for Dash {
    fn drop(&mut self) {
        self.env.ntl(&["dashboard", "stop"]);
    }
}

struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {} {}", self.status, self.body))
    }

    fn cookie(&self) -> String {
        let line = self.head.lines().find_map(|l| l.strip_prefix("Set-Cookie: ")).expect("a cookie");
        line.split(';').next().unwrap().to_string()
    }
}

struct Signed {
    cookie: String,
    csrf: String,
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn raw(port: u16, text: &[u8]) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
    stream.write_all(text).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
    Answer { status: head.split(' ').nth(1).unwrap().parse().unwrap(), head: head.into(), body: body.into() }
}

impl Dash {
    fn start(env: Env) -> Self {
        let port = free_port();
        let out = env.ntl(&["dashboard", "start", "--no-open", "--port", &port.to_string()]);
        assert_eq!(out.code, 0, "{}", out.json);
        assert_eq!(out.json["port"], port);
        Self { env, port }
    }

    /// `headers` replace the usual Host when they carry one.
    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
        let mut text = format!("{method} {path} HTTP/1.1\r\n");
        if !headers.iter().any(|(k, _)| *k == "Host") {
            text += &format!("Host: 127.0.0.1:{}\r\n", self.port);
        }
        for (k, v) in headers {
            text += &format!("{k}: {v}\r\n");
        }
        text += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
        raw(self.port, text.as_bytes())
    }

    /// What a page does while it waits. The first call has no cookie yet.
    fn ask(&self, cookie: &str) -> Answer {
        self.send("POST", "/api/login", &[("Content-Type", "application/json"), ("Cookie", cookie)], "{}")
    }

    /// A browser that shows its number: its waiting cookie and the number.
    fn asking(&self) -> (String, String) {
        let answer = self.ask("x=y");
        (answer.cookie(), answer.json()["number"].as_str().unwrap().to_string())
    }

    /// Types a number into a terminal while the page with `cookie` goes on asking.
    fn allow(&self, number: &str, cookie: &str) -> (Value, Answer) {
        let typed = self.env.command(&["dashboard", "allow", number]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut last = self.ask(cookie);
        for _ in 0..40 {
            if last.json()["ok"] == true {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            last = self.ask(cookie);
        }
        (common::parse(typed.wait_with_output().unwrap()).json, last)
    }

    fn sign_in(&self) -> Signed {
        let (waiting, number) = self.asking();
        let (typed, login) = self.allow(&number, &waiting);
        assert_eq!((typed["allowed"].as_bool(), login.json()["ok"].as_bool()), (Some(true), Some(true)), "{typed}");
        let cookie = login.cookie();
        let session = self.send("GET", "/api/session", &[("Cookie", &cookie)], "");
        Signed { csrf: session.json()["csrf"].as_str().unwrap().to_string(), cookie }
    }

    fn get(&self, who: &Signed, path: &str) -> Answer {
        self.send("GET", path, &[("Cookie", &who.cookie), ("X-NTL-CSRF", &who.csrf)], "")
    }

    fn post(&self, who: &Signed, path: &str, body: Value) -> Answer {
        let headers = [("Cookie", who.cookie.as_str()), ("Content-Type", "application/json"), ("X-NTL-CSRF", &who.csrf)];
        self.send("POST", path, &headers, &body.to_string())
    }

    fn clock(&self, shift: u64) {
        fs::write(self.env.dir.join("clock"), shift.to_string()).unwrap();
    }
}

#[test]
fn only_a_signed_in_page_of_this_origin_gets_in() {
    let dash = Dash::start(Env::ready(&[]));
    for path in ["/api/session", "/api/page/overview", "/api/page/projects", "/api/ping"] {
        assert_eq!(dash.send("GET", path, &[], "").status, 401, "{path}");
    }
    assert_eq!(dash.send("GET", "/api/session", &[("Cookie", &format!("ntl_dash_{}=00", dash.port))], "").status, 401);

    let who = dash.sign_in();
    assert_eq!(dash.get(&who, "/api/page/overview").status, 200);
    let cookie = ("Cookie", who.cookie.as_str());
    let other_port = format!("127.0.0.1:{}", dash.port + 1);
    for host in ["localhost", "evil.example", &other_port] {
        assert_eq!(dash.send("GET", "/api/page/overview", &[cookie, ("Host", host)], "").status, 403, "{host}");
        assert_eq!(dash.send("GET", "/", &[("Host", host)], "").status, 403, "{host}");
    }
    for (name, value) in [("Origin", "https://evil.example"), ("Origin", "null"), ("Sec-Fetch-Site", "cross-site")] {
        assert_eq!(dash.send("GET", "/api/page/overview", &[cookie, (name, value)], "").status, 403, "{name} {value}");
    }
    assert_eq!(dash.send("GET", "/api/page/overview", &[cookie, ("Sec-Fetch-Site", "same-site")], "").status, 403);

    // A change needs the token a page of another origin cannot read, and a JSON body no plain form can send.
    let json_type = ("Content-Type", "application/json");
    for token in [None, Some("0000")] {
        let mut headers = vec![cookie, json_type];
        headers.extend(token.map(|t| ("X-NTL-CSRF", t)));
        assert_eq!(dash.send("POST", "/api/unlock", &headers, r#"{"on":true}"#).status, 403);
    }
    let form = [cookie, ("Content-Type", "text/plain"), ("X-NTL-CSRF", &who.csrf)];
    assert_eq!(dash.send("POST", "/api/unlock", &form, r#"{"on":true}"#).status, 415);

    for path in ["/../etc/passwd", "/app.js/../../etc/passwd", "/%2e%2e/etc/passwd", "//etc/passwd", "/style.css.bak"] {
        assert_eq!(dash.send("GET", path, &[], "").status, 404, "{path}");
    }
    assert_eq!(dash.get(&who, "/api/page/../session").status, 404);
    let big = format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX: {}\r\n\r\n", dash.port, "a".repeat(20_000));
    assert_eq!(raw(dash.port, big.as_bytes()).status, 431);

    let page = dash.send("GET", "/", &[], "");
    assert_eq!(page.status, 200);
    assert!(page.head.contains("default-src 'none'; script-src 'self'"), "{}", page.head);
    assert!(page.head.contains("Cache-Control: no-store") && !page.head.contains("Access-Control-"), "{}", page.head);
}

#[test]
fn a_session_starts_read_only_and_changes_only_after_unlocking() {
    let dash = Dash::start(Env::ready(&[]));
    let pack = dash.env.pack();
    let workspace = dash.env.ntl(&["status"]).json;
    let task = pack["task_id"].as_str().unwrap();
    let who = dash.sign_in();
    let projects = dash.get(&who, "/api/page/projects").json();
    let workspace_id = projects["projects"][0]["workspace_id"].as_str().unwrap();
    let cancel = json!({"action": "task.cancel", "workspace": workspace_id, "task": task});

    let refused = dash.post(&who, "/api/action", cancel.clone());
    assert_eq!((refused.status, refused.json()["error"].as_str()), (403, Some("LOCKED")));
    assert_eq!(dash.env.ntl(&["status"]).json["status"], workspace["status"], "nothing changed");

    assert!(dash.post(&who, "/api/unlock", json!({"on": true})).json()["unlocked_s"].as_u64().unwrap() > 800);
    for bad in [
        json!({"action": "shell", "cmd": "id"}),
        json!({"action": "task.cancel", "workspace": "../..", "task": task}),
        json!({"action": "task.cancel", "workspace": workspace_id, "task": "--help"}),
        json!({"action": "profile.use", "profile": "--help"}),
        json!({"action": "skills.enable", "skill": "../x"}),
    ] {
        assert_eq!(dash.post(&who, "/api/action", bad.clone()).json()["ok"], false, "{bad}");
    }
    let done = dash.post(&who, "/api/action", cancel.clone()).json();
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(dash.env.ntl(&["status"]).json["status"], "PAUSED");
    let log = dash.get(&who, &format!("/api/page/log?task={task}")).json();
    assert!(log["events"].as_array().unwrap().iter().any(|e| e["event"] == "cancelled"), "{log}");

    // The emergency stop ends whatever is running.
    assert_eq!(dash.env.ntl(&["resume"]).code, 0);
    assert_eq!(dash.env.ntl(&["status"]).json["status"], "WAITING_USER");
    let stopped = dash.post(&who, "/api/action", json!({"action": "emergency"})).json();
    assert_eq!(
        (stopped["result"]["cancelled"][0].as_str(), stopped["result"]["errors"].as_array().map(Vec::len)),
        (Some(task), Some(0)),
        "{stopped}"
    );
    assert_eq!(dash.env.ntl(&["status"]).json["status"], "PAUSED");

    // The unlock ends by itself.
    dash.clock(901);
    assert_eq!(dash.post(&who, "/api/action", cancel).status, 403);
}

#[test]
fn only_the_browser_whose_number_was_typed_gets_in_once_and_not_for_long() {
    let dash = Dash::start(Env::new());
    let opened = dash.env.ntl(&["dashboard", "open", "--no-open"]).json;
    assert_eq!(opened["address"], format!("http://127.0.0.1:{}/", dash.port), "an address with nothing in it");
    let (mine, number) = dash.asking();
    // Another program on this machine asks as well. It has a number of its own, and seeing mine does not help it.
    let (theirs, other) = dash.asking();
    assert_ne!(number, other);
    let answer = dash.ask(&mine);
    assert!(!answer.body.contains(mine.split_once('=').unwrap().1), "the cookie is never said aloud");
    let (_, login) = dash.allow(&number, &mine);
    assert!(login.json()["ok"] == true && login.head.contains("HttpOnly; SameSite=Strict; Path=/"), "{}", login.head);
    assert_eq!(dash.ask(&theirs).json()["waiting"], true);
    assert!(dash.ask(&mine).json()["ok"].is_null(), "a yes is good once");
    assert_eq!(dash.env.ntl(&["dashboard", "allow", "12ab56"]).json["error"], "SCHEMA");
    let nobody = if other == "000000" { "000001" } else { "000000" };
    assert_eq!(dash.env.ntl(&["dashboard", "allow", nobody]).json["error"], "NOT_FOUND");
    assert!(!dash.env.dir.join("state/ntl/dashboard.allow").exists());

    let (late, number) = dash.asking();
    dash.clock(181);
    assert_ne!(dash.ask(&late).json()["number"], number, "a number lives three minutes");

    // The page's own polling does not count as the user being there.
    dash.clock(0);
    let who = dash.sign_in();
    dash.clock(3000);
    assert_eq!(dash.get(&who, "/api/ping").status, 200);
    dash.clock(3700);
    assert_eq!(dash.get(&who, "/api/session").status, 401, "idle for an hour");

    dash.clock(0);
    let who = dash.sign_in();
    assert_eq!(dash.post(&who, "/api/logout", json!({})).status, 200);
    assert_eq!(dash.get(&who, "/api/session").status, 401);
}

#[test]
fn an_old_dashboard_tab_cannot_follow_profile_switches_or_borrow_a_new_cookie() {
    let dash = Dash::start(Env::ready(&[]));
    let first = dash.sign_in();
    let added = dash.env.ntl(&["profile", "add", "B"]).json;
    let id = added["id"].as_str().unwrap();
    assert_eq!(dash.get(&first, "/api/page/overview").json()["projects"], 1);
    assert_eq!(dash.post(&first, "/api/unlock", json!({"on": true})).status, 200);
    let switched = dash.post(&first, "/api/action", json!({"action": "profile.use", "profile": id}));
    assert_eq!(switched.json()["result"]["active"], id);
    assert_eq!(dash.get(&first, "/api/page/overview").status, 401);
    assert_eq!(dash.post(&first, "/api/action", json!({"action": "tunnel.stop"})).status, 401);

    let second = dash.sign_in();
    assert_eq!(dash.get(&second, "/api/page/overview").json()["projects"], 0);
    assert_eq!(dash.post(&second, "/api/action", json!({"action": "tunnel.stop"})).status, 403);
    let old_tab = Signed { csrf: first.csrf.clone(), cookie: second.cookie.clone() };
    assert_eq!(dash.get(&old_tab, "/api/page/overview").status, 401);
    assert_eq!(dash.get(&second, "/api/page/overview").status, 200);

    assert_eq!(dash.env.ntl(&["profile", "use", "default"]).json["active"], "default");
    assert_eq!(dash.get(&second, "/api/session").status, 401);
    assert_eq!(dash.get(&first, "/api/session").status, 401);
    let back = dash.sign_in();
    assert_eq!(dash.get(&back, "/api/page/overview").json()["projects"], 1);

    // Binding changes invalidate authorization even without a profile alias change.
    fs::write(dash.env.dir.join("state/ntl/account-epoch"), "rotated-by-binding").unwrap();
    assert_eq!(dash.get(&back, "/api/session").status, 401);
}

#[test]
fn it_listens_on_loopback_only_runs_once_and_stops() {
    let env = Env::new();
    assert_eq!(env.ntl(&["dashboard", "open", "--no-open"]).json["error"], "STATE", "no link without a server");
    let first = env.ntl(&["dashboard", "start", "--no-open"]);
    assert_eq!((first.code, first.json["started"].as_bool()), (0, Some(true)), "{}", first.json);
    let port = u16::try_from(first.json["port"].as_u64().unwrap()).unwrap();
    let pid = first.json["pid"].as_u64().unwrap();
    let dash = Dash { env, port };
    assert!((8787..=8799).contains(&port));

    let again = dash.env.ntl(&["dashboard", "start", "--no-open"]).json;
    assert_eq!((again["started"].as_bool(), again["pid"].as_u64()), (Some(false), Some(pid)), "{again}");
    assert_eq!(dash.env.ntl(&["dashboard", "status"]).json["running"], true);

    // 0100007F is 127.0.0.1. A wildcard socket would answer on every address, this one included.
    let sockets = fs::read_to_string("/proc/net/tcp").unwrap();
    let listening: Vec<&str> = sockets
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (_, local, _, state) = (f.next()?, f.next()?, f.next()?, f.next()?);
            (state == "0A" && local.ends_with(&format!(":{port:04X}"))).then_some(local)
        })
        .collect();
    assert_eq!(listening, [format!("0100007F:{port:04X}")]);
    assert!(TcpStream::connect(("127.0.0.2", port)).is_err());

    assert_eq!(dash.env.ntl(&["dashboard", "stop"]).json["stopped"], true);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    assert!(!cmdline.windows(5).any(|w| w == b"serve"), "the process ended");
    assert_eq!(dash.env.ntl(&["dashboard", "status"]).json["running"], false);
    assert_eq!(dash.env.ntl(&["dashboard", "stop"]).json["stopped"], false);
}

#[test]
fn no_page_shows_a_key_a_code_a_chat_address_or_what_was_written() {
    let env = Env::ready(&[]);
    let pack = env.ntl(&["pack", "--yes", "PLANTED-REQUEST sửa calc.py"]).json;
    let task = pack["task_id"].as_str().unwrap().to_string();
    let status = env.ntl(&["status"]).json;
    let ntl = env.dir.join("config/ntl");
    let state = env.dir.join("state/ntl");
    let key = "sk-PLANTED0KEY0123456789abcdef";
    fs::write(ntl.join("tunnel.key"), key).unwrap();
    fs::write(
        ntl.join("tunnel.json"),
        json!({"tunnel_id": "tunnel_PLANTEDID", "client": "/bin/false", "client_sha256": "PLANTED-SUM"}).to_string(),
    )
    .unwrap();

    let workspace = env.ntl(&["modes"]).json["workspace_id"].as_str().unwrap().to_string();
    let link = state.join("relay/0123456789abcdef");
    fs::create_dir_all(&link).unwrap();
    let epoch = fs::read_to_string(state.join("account-epoch")).unwrap_or_default();
    let turn = json!({"id": "t1", "key": "PLANTED-TURNKEY", "state": "SENT", "text": "PLANTED-MESSAGE", "token_sha256": "PLANTED-TOKEN",
        "task_id": task, "deadline": 4_000_000_000u64, "answer": "PLANTED-ANSWER", "answer_sha256": null});
    let card = json!({"secret_sha256": "PLANTED-CARD", "mock": true, "seen_at": 1, "conversation": "PLANTED-CONVERSATION"});
    let record = json!({"schema_version": 1, "link_id": "0123456789abcdef", "workspace_id": workspace, "session": "ses_1",
        "mode": "auto", "created_at": 1, "account_epoch": epoch, "code_sha256": "PLANTED-CODE", "card": card, "turn": turn});
    fs::write(link.join("link.json"), record.to_string()).unwrap();
    fs::write(
        link.join("chat.json"),
        json!({"url": "https://chatgpt.com/c/PLANTED-CHAT", "conversation": "PLANTED-CONVERSATION"}).to_string(),
    )
    .unwrap();

    // A proposal whose words came from the model, and a reason that quotes an address and a key.
    let file = state.join("tasks").join(&task).join("state.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    saved["reason"] = json!(format!("xem https://chatgpt.com/c/PLANTED-REASON với {key}"));
    saved["proposals"] = json!({"a".repeat(64): {"changes": [{"path": "calc.py", "old_sha256": null, "diff": format!("+k = '{key}'\n")}],
        "summary": "PLANTED-SUMMARY", "approved": false, "applied": false}});
    saved["receipts"] = json!({"k": {"content_sha256": "x", "result": {"answer": "PLANTED-RECEIPT"}}});
    fs::write(&file, saved.to_string()).unwrap();
    let events = state.join("tasks").join(&task).join("events.jsonl");
    let mut log = fs::read_to_string(&events).unwrap();
    log += &format!("{}\n", json!({"at": 1, "event": "note", "detail": {"text": "PLANTED-EVENT", "outcome": "passed"}}));
    fs::write(&events, log).unwrap();

    let dash = Dash::start(env);
    let who = dash.sign_in();
    let mut pages: Vec<String> = [
        "overview", "profiles", "browser", "keys", "tunnel", "mcp", "models", "projects", "sessions", "skills", "harness", "log",
        "metrics", "updates",
    ]
    .map(String::from)
    .to_vec();
    pages.extend([format!("task?task={task}"), format!("log?task={task}"), format!("mcp-test?workspace={workspace}")]);
    let mut shown = String::new();
    for page in &pages {
        let answer = dash.get(&who, &format!("/api/page/{page}"));
        assert_eq!(answer.status, 200, "{page}: {}", answer.body);
        assert!(!answer.body.contains("PLANTED"), "{page}: {}", answer.body);
        shown += &answer.body;
    }
    // The planted records were really read, so the silence above means something.
    assert!(shown.contains(r#""session":"ses_1""#), "relay link is listed");
    assert!(shown.contains("[đoạn chat]") && shown.contains("[ĐÃ CHE]"), "reason is listed, cleaned");
    assert!(status["task_id"] == task.as_str() && shown.contains(&task));
}
