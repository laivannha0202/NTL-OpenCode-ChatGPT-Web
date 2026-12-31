//! V6.1: files and answers survive whatever goes wrong between OpenCode and ChatGPT. The real `ntl web-host` runs in a
//! network of its own beside a script that sends what OpenCode sends; ChatGPT is a test client on the MCP side.
mod common;
use common::{Env, Mcp, sha};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const MIB: usize = 1024 * 1024;
const MOCK: &[&str] = &["mcp", "serve", "--web", "--mock"];

/// Sends each request of `plan.json` in turn and writes what comes back, as it comes, to `out-<n>`.
const OPENCODE: &str = r#"
import http.client, json, os, pathlib, socket, sys, threading, time
here = pathlib.Path(sys.argv[1])
settings = json.loads(os.environ["OPENCODE_CONFIG_CONTENT"])["providers"]["ntl-web"]["settings"]
port = int(settings["baseURL"].split(":")[2].split("/")[0])
for n, ask in enumerate(json.loads((here / "plan.json").read_text())):
    if ask.get("pause"):
        while not (here / ask["pause"]).exists(): time.sleep(.02)
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    head = {"Authorization": "Bearer " + settings["apiKey"], "x-opencode-session": ask["session"], "traceparent": "00-" + ask["trace"] + "-0123456789abcdef-01"}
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

struct Web {
    env: Env,
    runs: std::cell::Cell<u32>,
}

struct Host {
    child: Child,
    dir: PathBuf,
}

impl Host {
    fn exit(mut self) -> i32 {
        self.child.wait().unwrap().code().unwrap_or(-1)
    }

    fn out(&self, n: usize) -> String {
        fs::read_to_string(self.dir.join(format!("out-{n}"))).unwrap_or_default()
    }

    fn wait(&self, n: usize, needle: &str) -> String {
        until(needle, || Some(self.out(n)).filter(|t| t.contains(needle)))
    }

    fn go(&self, name: &str) {
        fs::write(self.dir.join(name), "").unwrap();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < end, "never came: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn text(said: &str) -> Value {
    json!([{"type": "text", "text": said}])
}

/// A user message with files of its own.
fn with(said: &str, files: &[Vec<u8>]) -> Value {
    use base64::Engine;
    let mut parts = vec![json!({"type": "text", "text": said})];
    parts.extend(files.iter().map(|f| {
        let data = base64::prelude::BASE64_STANDARD.encode(f);
        json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{data}")}})
    }));
    json!(parts)
}

fn ask(session: &str, trace: char, content: Value) -> Value {
    json!({"session": session, "model": "auto", "trace": trace.to_string().repeat(32), "messages": [{"role": "user", "content": content}]})
}

/// A picture of `size` bytes exactly. Decoders stop at the end mark; the user's file is still that big.
fn png(size: usize) -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(8, 8).write_to(&mut out, image::ImageFormat::Png).unwrap();
    let mut out = out.into_inner();
    assert!(out.len() <= size);
    out.resize(size, 0);
    out
}

impl Web {
    fn new() -> Self {
        let env = Env::ready(&["--write", "auto"]);
        let web = Self { env, runs: std::cell::Cell::new(0) };
        let file = web.env.dir.join(format!("config/ntl/projects/{}.json", web.workspace()));
        let mut project: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        project["share_acknowledged"] = json!(true);
        fs::write(file, project.to_string()).unwrap();
        fs::write(web.env.dir.join("opencode.py"), OPENCODE).unwrap();
        web
    }

    fn workspace(&self) -> String {
        sha(fs::canonicalize(&self.env.repo).unwrap().to_str().unwrap().as_bytes())[..16].into()
    }

    fn host(&self, plan: Value, vars: &[(&str, &str)]) -> Host {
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

    fn attach(&self, session: &str, args: &[&str]) -> Value {
        self.env.ntl(&[&["attach", "--session", session], args].concat()).json
    }

    fn put(&self, session: &str, name: &str, bytes: &[u8]) -> Value {
        let path = self.env.dir.join(name);
        fs::write(&path, bytes).unwrap();
        let out = self.attach(session, &["add", path.to_str().unwrap()]);
        assert!(out["added"].is_array(), "{out}");
        out["added"][0].clone()
    }

    fn tray(&self, session: &str) -> Vec<Value> {
        self.attach(session, &["list"])["items"].as_array().unwrap().iter().map(|i| i["id"].clone()).collect()
    }

    fn links(&self) -> Vec<Value> {
        let dirs = fs::read_dir(self.env.dir.join("state/ntl/relay")).into_iter().flatten().flatten();
        dirs.filter_map(|d| serde_json::from_slice(&fs::read(d.path().join("link.json")).ok()?).ok()).collect()
    }

    fn turn(&self, session: &str) -> Value {
        let mut turn = self.links().into_iter().find(|l| l["session"] == session).map_or(Value::Null, |l| l["turn"].clone());
        // States that 0.6.0 does not know stand beside the ones it does.
        if turn["ended"].is_string() {
            assert!(["ANSWERED", "CANCELLED"].contains(&turn["state"].as_str().unwrap()));
            turn["state"] = turn["ended"].take();
        }
        turn
    }

    fn queued(&self, session: &str) -> Value {
        until("a queued turn", || Some(self.turn(session)).filter(|t| t["state"] == "QUEUED"))
    }

    fn tasks(&self) -> usize {
        fs::read_dir(self.env.dir.join("state/ntl/tasks")).map_or(0, Iterator::count)
    }

    /// Opens the card of a session with the code its host offers.
    fn pair(&self, mcp: &mut Mcp, session: &str) -> String {
        let code = until("a code", || {
            self.links().into_iter().find(|l| l["session"] == session)?["invite"].as_str().map(str::to_string)
        });
        let reply = mcp.request("tools/call", json!({"name": "open_relay", "arguments": {"code": code}}));
        reply["result"]["_meta"]["ntl/card"].as_str().unwrap_or_else(|| panic!("{reply}")).into()
    }
}

/// What the chat got: the message, its task token and its turn token.
fn receive(mcp: &mut Mcp, card: &str) -> (String, String, String) {
    let turn =
        until("a message", || Some(mcp.call("relay_next", json!({"card": card})).unwrap()).filter(|t| t["text"].is_string()));
    let sent = json!({"card": card, "turn_id": turn["turn_id"], "outcome": "accepted"});
    assert_eq!(mcp.call("relay_sent", sent).unwrap()["open"], true);
    let text = turn["text"].as_str().unwrap().to_string();
    let word = |mark: &str| text.split_once(mark).unwrap().1.split_whitespace().next().unwrap().to_string();
    let (task, token) = (word("task_token: "), word("với turn_token "));
    (text, task, token)
}

fn reply(mcp: &mut Mcp, token: &str, text: &str) -> Result<Value, String> {
    mcp.call("submit_reply", json!({"turn_token": token, "text": text}))
}

/// The attachment ids a message names, in its order.
fn named(message: &str) -> Vec<String> {
    message
        .split("attachment_id ")
        .skip(1)
        .filter_map(|p| p.split_once(':'))
        .map(|(id, _)| id.to_string())
        .filter(|id| id.starts_with("att_"))
        .collect()
}

#[test]
fn direct_and_tray_files_have_one_limit_and_a_refusal_changes_nothing() {
    let web = Web::new();
    for n in 0..4 {
        web.put("s1", &format!("k{n}.txt"), format!("khay {n}").as_bytes());
    }
    let held = web.tray("s1");
    let small = || png(200);
    // Five and four: each source alone is fine.
    let host = web.host(json!([ask("s1", 'a', with("năm và bốn", &[small(), small(), small(), small(), small()]))]), &[]);
    let said = host.wait(0, "LIMIT");
    assert!(said.starts_with("400") && said.contains("9 tệp") && said.contains("5 tệp gửi trực tiếp"), "{said}");
    assert_eq!(host.exit(), 0);
    assert_eq!(
        (web.tray("s1"), web.turn("s1"), web.tasks()),
        (held.clone(), Value::Null, 0),
        "no turn, no task, the tray as it was"
    );
    // Four and four is exactly the limit, and all of them arrive in the order the user is shown.
    let host = web.host(json!([ask("s1", 'b', with("bốn và bốn", &[small(), small(), small(), small()]))]), &[]);
    let turn = web.queued("s1");
    let shown = host.wait(0, "8. ");
    let files = turn["files"].as_array().unwrap();
    let ids: Vec<&str> = files.iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(named(turn["text"].as_str().unwrap()), ids, "told in the same order");
    let names: Vec<&str> = files.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["anh-1", "anh-2", "anh-3", "anh-4", "k0.txt", "k1.txt", "k2.txt", "k3.txt"]);
    assert!(shown.contains("1. anh-1") && shown.contains("5. k0.txt") && shown.contains("từ khay"), "{shown}");
    assert_eq!(json!(ids[4..]), json!(held), "a file keeps the id the user saw");
    assert!(web.tray("s1").is_empty());
}

#[test]
fn the_limit_counts_what_the_user_chose_not_what_is_left_of_it() {
    let web = Web::new();
    // Every one of these shrinks to a few bytes on the way in.
    web.put("s1", "khay.png", &png(10 * MIB + 1));
    let two = [png(11 * MIB), png(11 * MIB)];
    let host = web.host(json!([ask("s1", 'a', with("quá một byte", &two))]), &[]);
    let said = host.wait(0, "LIMIT");
    assert!(said.contains(&(32 * MIB + 1).to_string()), "{said}");
    drop(host);
    assert_eq!((web.tray("s1").len(), web.turn("s1"), web.tasks()), (1, Value::Null, 0));
    web.attach("s1", &["remove", "all"]);
    web.put("s1", "khay.png", &png(10 * MIB));
    let _host = web.host(json!([ask("s1", 'b', with("vừa đủ", &two))]), &[]);
    assert_eq!(web.queued("s1")["files"].as_array().unwrap().len(), 3);
    // The other way round: the tray holds most of it.
    web.put("s2", "a.png", &png(11 * MIB));
    web.put("s2", "b.png", &png(11 * MIB));
    let host = web.host(json!([ask("s2", 'c', with("ngược lại", &[png(10 * MIB + 1)]))]), &[]);
    host.wait(0, "LIMIT");
    assert_eq!((web.tray("s2").len(), web.turn("s2")), (2, Value::Null));
    // Adding again and again gets nothing past it either, the same file or not.
    for _ in 0..8 {
        web.put("s3", "x.txt", b"x");
    }
    let path = web.env.dir.join("x.txt");
    assert_eq!(web.attach("s3", &["add", path.to_str().unwrap()])["error"], "LIMIT");
    assert_eq!(web.tray("s3").len(), 8);
}

#[test]
fn a_bad_file_among_good_ones_stops_the_request_before_anything_moves() {
    let web = Web::new();
    web.put("s1", "a.txt", b"a");
    let mut torn = png(300);
    torn.truncate(40);
    let host = web.host(json!([ask("s1", 'a', with("tệp cuối hỏng", &[png(300), torn]))]), &[]);
    assert!(host.wait(0, "BAD_FILE").starts_with("400"));
    assert_eq!((web.tray("s1").len(), web.turn("s1"), web.tasks()), (1, Value::Null, 0));
}

#[test]
fn a_tray_outlives_a_hand_over_that_fails() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(json!([ask("s1", 'a', text("mở đầu")), {"pause": "go", "session": "s1", "model": "auto", "trace": "b".repeat(32),
        "messages": [{"role": "user", "content": text("mở đầu")}, {"role": "assistant", "content": "xong"}, {"role": "user", "content": text("xem ảnh")}]}]), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, _, token) = receive(&mut mcp, &card);
    let task = web.turn("s1")["task_id"].as_str().unwrap().to_string();
    reply(&mut mcp, &token, "xong").unwrap();
    host.wait(0, "xong");
    web.put("s1", "a.png", &png(300));
    web.put("s1", "b.png", &png(400));
    let held = web.tray("s1");
    // Something is in the way of the task's own copy, as a full disk or a lost permission would be.
    let place = web.env.dir.join("state/ntl/tasks").join(&task).join("attach");
    fs::write(&place, "").unwrap();
    host.go("go");
    assert!(host.wait(1, "\"code\"").contains("IO"));
    assert_eq!(web.tray("s1"), held, "nothing lost, same order");
    drop(host);
    // The user decides to send again. Every file goes, once.
    fs::remove_file(place).unwrap();
    let _host = web.host(json!([ask("s1", 'c', text("xem ảnh, lần nữa"))]), &[]);
    let (message, _, _) = receive(&mut mcp, &card);
    assert_eq!(json!(named(&message)), json!(held));
    assert!(web.tray("s1").is_empty());
}

#[test]
fn a_crash_on_either_side_of_the_turn_neither_loses_nor_doubles_a_file() {
    for (point, went) in [("reserved", false), ("task-open", false), ("half-stored", false), ("stored", false), ("queued", true)]
    {
        let web = Web::new();
        // The fault is also in `attach add`, so the tray is filled without it.
        web.put("s1", "a.png", &png(300));
        web.put("s1", "b.txt", b"hai");
        let held = web.tray("s1");
        let host = web.host(json!([ask("s1", 'a', text("lần một"))]), &[("NTL_FAULT", point)]);
        assert_eq!(host.exit(), 86, "{point}");
        assert_eq!(web.turn("s1").is_null(), !went, "{point}");
        // A new process finds out from the disk alone.
        assert_eq!(web.tray("s1"), if went { vec![] } else { held.clone() }, "{point}");
        let _host = web.host(json!([ask("s1", 'b', text("lần hai"))]), &[]);
        let turn = until("the second request", || {
            Some(web.turn("s1")).filter(|t| t["text"].as_str().is_some_and(|t| t.contains("lần hai")))
        });
        let ids = json!(turn["files"].as_array().unwrap().iter().map(|f| f["id"].clone()).collect::<Vec<_>>());
        assert_eq!(ids, if went { json!([]) } else { json!(held) }, "{point}");
        assert!(web.tray("s1").is_empty(), "{point}");
        let left: Vec<_> = fs::read_dir(web.env.dir.join("state/ntl/relay"))
            .unwrap()
            .flatten()
            .filter(|d| d.path().join("handover.json").exists())
            .collect();
        assert!(left.is_empty(), "{point}: a note was left behind");
    }
}

#[test]
fn a_full_disk_at_any_step_leaves_the_tray_and_the_next_request_alone() {
    for point in ["reserve", "store", "queue"] {
        let web = Web::new();
        web.put("s1", "a.png", &png(300));
        let held = web.tray("s1");
        let host = web.host(json!([ask("s1", 'a', text("hỏng"))]), &[("NTL_BROKEN", point)]);
        assert!(host.wait(0, "\"code\"").contains("No space left"), "{point}");
        assert_eq!((web.tray("s1"), web.turn("s1")), (held.clone(), Value::Null), "{point}");
        drop(host);
        let _host = web.host(json!([ask("s1", 'b', text("gửi lại"))]), &[]);
        assert_eq!(web.queued("s1")["files"][0]["id"], held[0], "{point}");
    }
}

#[test]
fn terminals_do_not_take_each_others_files_or_turns() {
    let web = Web::new();
    let (mine, theirs) = (web.put("s1", "a.txt", b"mot"), web.put("s2", "b.txt", b"hai"));
    let one = web.host(json!([ask("s1", 'a', text("phiên một"))]), &[]);
    let first = web.queued("s1");
    web.put("s1", "sau.txt", b"sau");
    // The same session in a second terminal: refused, and nothing of the first is touched.
    let two = web.host(json!([ask("s1", 'b', text("chen vào")), ask("s2", 'c', text("phiên hai"))]), &[]);
    assert!(two.wait(0, "terminal khác").starts_with("400"));
    let second = web.queued("s2");
    assert_eq!((&first["files"][0]["id"], &second["files"][0]["id"]), (&mine, &theirs));
    assert_eq!(first["files"].as_array().unwrap().len() + second["files"].as_array().unwrap().len(), 2);
    assert_eq!(web.turn("s1")["id"], first["id"]);
    assert_eq!(web.tray("s1").len(), 1, "added later, waits for the next request");
    assert!(one.out(0).contains("a.txt") && !one.out(0).contains("b.txt"));
}

#[test]
fn an_answer_that_was_stored_but_not_shown_is_read_again_without_a_new_turn() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let first = ask("s1", 'a', text("hỏi"));
    let host = web.host(json!([first]), &[("NTL_FAULT", "answered")]);
    let card = web.pair(&mut mcp, "s1");
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "lời thật của lượt này").unwrap();
    assert_eq!(host.exit(), 86, "gone after the answer was stored and before OpenCode had it");
    let turn = web.env.ntl(&["report"]).json["turn"].clone();
    assert_eq!((&turn["answer"], &turn["state"]), (&json!("lời thật của lượt này"), &json!("ANSWERED")));
    assert_eq!((&turn["shown_in_opencode_at"], &turn["answers_this_request"]), (&Value::Null, &json!(true)));
    let id = web.turn("s1")["id"].clone();
    // OpenCode tries the same request again.
    let host = web.host(json!([first]), &[]);
    host.wait(0, "lời thật của lượt này");
    assert_eq!(host.exit(), 0);
    assert_eq!(web.turn("s1")["id"], id);
    assert_eq!(mcp.call("relay_next", json!({"card": card})).unwrap()["turn_id"], Value::Null, "the chat hears nothing");
    assert!(web.env.ntl(&["report"]).json["turn"]["shown_in_opencode_at"].is_u64());
    // The user says the very same thing once more. That is a new request.
    let _host = web.host(json!([ask("s1", 'b', text("hỏi"))]), &[]);
    let (message, _, _) = receive(&mut mcp, &card);
    assert!(message.contains("hỏi") && web.turn("s1")["id"] != id);
}

#[test]
fn a_try_that_broke_off_half_way_joins_the_turn_it_began() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let mut again = ask("s1", 'a', text("hỏi"));
    // What OpenCode had received before the connection broke comes back as half an answer.
    again["messages"] = json!([{"role": "user", "content": text("hỏi")}]);
    let host = web.host(json!([ask("s1", 'a', text("hỏi"))]), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "một").unwrap();
    host.wait(0, "một");
    drop(host);
    let id = web.turn("s1")["id"].clone();
    again["messages"] = json!([{"role": "assistant", "content": "> ntl: đang"}, {"role": "user", "content": text("hỏi")}]);
    let host = web.host(json!([again]), &[]);
    host.wait(0, "một");
    assert_eq!(web.turn("s1")["id"], id);
}

#[test]
fn a_request_called_off_does_not_cost_the_answer_before_it() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(json!([ask("s1", 'a', text("một"))]), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "CÂU TRẢ LỜI MỘT").unwrap();
    host.wait(0, "CÂU TRẢ LỜI MỘT");
    drop(host);
    let mut called_off = ask("s1", 'b', text("hai"));
    called_off["esc"] = json!("esc");
    let host = web.host(json!([called_off, ask("s1", 'c', text("ba"))]), &[]);
    let (_, _, second) = receive(&mut mcp, &card);
    host.go("esc");
    // The answer to what was called off comes late. It is refused, and says that the chat is free again.
    until("the second turn to end", || (web.turn("s1")["state"] != "SENT").then_some(()));
    assert_eq!(reply(&mut mcp, &second, "CÂU TRẢ LỜI HAI"), Err("STALE".into()));
    let (message, _, third) = receive(&mut mcp, &card);
    assert!(message.contains("CÂU TRẢ LỜI MỘT") && !message.contains("CÂU TRẢ LỜI HAI"), "{message}");
    assert_eq!(reply(&mut mcp, &second, "CÂU TRẢ LỜI HAI"), Err("UNAUTHORIZED".into()), "an old code opens nothing new");
    reply(&mut mcp, &third, "ba").unwrap();
    assert_eq!(reply(&mut mcp, &third, "ba").unwrap()["replayed"], true);
    assert_eq!(reply(&mut mcp, &third, "bốn"), Err("ID_REUSE".into()));
    assert!(!host.wait(1, "ba").contains("HAI"));
}

#[test]
fn work_without_words_is_shown_as_such_and_the_words_may_still_come() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(
        json!([ask("s1", 'a', text("sửa calc.py")), {"pause": "go", "session": "s1", "model": "auto", "trace": "b".repeat(32),
        "messages": [{"role": "user", "content": text("vì sao")}]}]),
        &[],
    );
    let card = web.pair(&mut mcp, "s1");
    let (_, task, token) = receive(&mut mcp, &card);
    let change =
        json!({"task_token": task, "request_id": "p", "summary": "s", "changes": [web.env.change("calc.py", common::FIX)]});
    let patch = mcp.call("propose_patch", change).unwrap()["patch_sha256"].clone();
    mcp.call("apply_approved_patch", json!({"task_token": task, "request_id": "a", "patch_sha256": patch})).unwrap();
    assert_eq!(
        mcp.call("run_named_test", json!({"task_token": task, "request_id": "t", "test_id": "unit"})).unwrap()["task_status"],
        "DONE"
    );
    fs::write(web.env.dir.join("clock"), "100").unwrap();
    let shown = host.wait(0, "Diff:");
    assert!(
        shown.contains("REPLY_MISSING") && shown.contains("không phải lời của ChatGPT") && shown.contains("calc.py"),
        "{shown}"
    );
    let turn = |web: &Web| web.env.ntl(&["report"]).json["turn"].clone();
    assert_eq!(
        (&turn(&web)["state"], &turn(&web)["answer"]),
        (&json!("REPLY_MISSING"), &Value::Null),
        "nothing passes for its words"
    );
    assert_eq!(reply(&mut mcp, &format!("{}x", &token[..token.len() - 1]), "sai mã").unwrap_err(), "STALE");
    assert_eq!(reply(&mut mcp, &token, "lời đến muộn").unwrap()["accepted"], true);
    assert_eq!((&turn(&web)["answer"], &turn(&web)["late"]), (&json!("lời đến muộn"), &json!(true)));
    assert_eq!(web.env.ntl(&["status"]).json["status"], "DONE", "the late words change nothing about the work");
    host.go("go");
    host.wait(1, "CÓ CÂU TRẢ LỜI CHƯA HIỆN");
    let (message, _, _) = receive(&mut mcp, &card);
    assert!(message.contains("lời đến muộn") && !message.contains("REPLY_MISSING"), "{message}");
}

#[test]
fn work_that_goes_on_is_not_cut_off_and_an_hour_ends_it() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(json!([ask("s1", 'a', text("việc dài"))]), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, task, token) = receive(&mut mcp, &card);
    let clock = |s: u32| fs::write(web.env.dir.join("clock"), s.to_string()).unwrap();
    for at in [800, 1400, 2200] {
        clock(at);
        mcp.call("project_summary", json!({"task_token": task})).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(web.turn("s1")["state"], "STARTED", "{at}: past the first deadline, and still at work");
    }
    clock(3700);
    host.wait(0, "EXPIRED");
    assert_eq!(web.turn("s1")["state"], "EXPIRED");
    assert!(reply(&mut mcp, &token, "quá muộn").is_err());
    assert!(mcp.call("project_summary", json!({"task_token": task})).is_err());
}

#[test]
fn a_file_chatgpt_never_opened_is_named_under_its_answer() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(json!([ask("s1", 'a', with("xem", &[png(300), png(400)]))]), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (message, task, token) = receive(&mut mcp, &card);
    let ids = named(&message);
    mcp.call("view_attachment", json!({"task_token": task, "attachment_id": ids[1]})).unwrap();
    reply(&mut mcp, &token, "tôi đã xem cả hai").unwrap();
    let shown = host.wait(0, "CHƯA MỞ");
    let missed = shown.split_once("CHƯA MỞ").unwrap().1;
    assert!(missed.contains("anh-1") && !missed.contains("anh-2"), "{missed}");
    assert_eq!(web.turn("s1")["viewed"], json!([ids[1]]));
}

/// A session whose chat is open, idle, and in a host that lets an app begin chats.
fn carrier(web: &Web, mcp: &mut Mcp) -> String {
    let host = web.host(json!([ask("s0", '0', text("mở đầu"))]), &[]);
    let card = web.pair(mcp, "s0");
    let (_, _, token) = receive(mcp, &card);
    reply(mcp, &token, "xong").unwrap();
    host.wait(0, "xong");
    assert_eq!(host.exit(), 0);
    assert_eq!(idle(mcp, &card)["pair"], Value::Null);
    card
}

/// What an idle card of a capable host does every other second.
fn idle(mcp: &mut Mcp, card: &str) -> Value {
    mcp.call("relay_next", json!({"card": card, "view": "0123+new"})).unwrap()
}

fn taken(mcp: &mut Mcp, card: &str) -> Value {
    until("a request to carry", || Some(idle(mcp, card)["pair"].clone()).filter(Value::is_object))
}

fn posted(mcp: &mut Mcp, card: &str, pair: &Value, outcome: &str) -> Value {
    mcp.call("relay_sent", json!({"card": card, "turn_id": pair["id"], "outcome": outcome})).unwrap()["open"].clone()
}

fn tokens(pair: &Value) -> (String, String) {
    let text = pair["text"].as_str().unwrap();
    let word = |mark: &str| text.split_once(mark).unwrap().1.split_whitespace().next().unwrap().to_string();
    (word("task_token: "), word("với turn_token "))
}

#[test]
fn a_new_session_is_answered_without_pairing_when_another_chat_is_open() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let card = carrier(&web, &mut mcp);
    let second = json!({"pause": "go", "session": "s1", "model": "auto", "trace": "b".repeat(32),
        "messages": [{"role": "user", "content": text("một")}, {"role": "user", "content": text("còn hai thì sao")}]});
    let host = web.host(json!([ask("s1", 'a', text("một")), second]), &[]);
    let pair = taken(&mut mcp, &card);
    assert!(pair["text"].as_str().unwrap().contains("một"));
    assert_eq!(idle(&mut mcp, &card)["pair"], Value::Null, "it leaves once");
    assert_eq!(posted(&mut mcp, &card, &pair, "accepted"), true);
    assert_eq!(posted(&mut mcp, &card, &pair, "accepted"), false, "and is reported once");
    let (_, token) = tokens(&pair);
    reply(&mut mcp, &token, "MỘT LÀ SỐ LẺ").unwrap();
    let shown = host.wait(0, "MỘT LÀ SỐ LẺ");
    assert!(!shown.contains("open_relay"), "nobody was asked to pair anything: {shown}");
    assert!(host.wait(0, "UNKNOWN").contains("đoạn chat riêng"), "the mode is not claimed");
    // The next question goes to yet another chat, which has seen nothing, so it takes the answer along.
    host.go("go");
    let pair = taken(&mut mcp, &card);
    let said = pair["text"].as_str().unwrap();
    assert!(said.contains("còn hai thì sao") && said.contains("MỘT LÀ SỐ LẺ") && said.contains("- Yêu cầu 1: một"), "{said}");
    posted(&mut mcp, &card, &pair, "accepted");
    let (_, token) = tokens(&pair);
    let answered =
        mcp.request("tools/call", json!({"name": "submit_reply", "arguments": {"turn_token": token, "text": "hai là số chẵn"}}));
    host.wait(1, "hai là số chẵn");
    drop(host);
    // The user opens that chat after all. Its card is this session's from then on.
    let own = answered["result"]["_meta"]["ntl/card"].as_str().unwrap().to_string();
    idle(&mut mcp, &own);
    let _host = web.host(json!([ask("s1", 'c', text("ba"))]), &[]);
    let (message, _, _) = receive(&mut mcp, &own);
    assert!(message.contains("ba"));
    assert_eq!(idle(&mut mcp, &card)["pair"], Value::Null);
}

#[test]
fn a_request_nobody_could_carry_waits_for_the_user_and_a_doubtful_one_is_not_repeated() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let card = carrier(&web, &mut mcp);
    let host = web.host(json!([ask("s1", 'a', text("bị từ chối"))]), &[]);
    let pair = taken(&mut mcp, &card);
    assert_eq!(posted(&mut mcp, &card, &pair, "refused"), true);
    assert!(host.wait(0, "open_relay").contains("Chưa có gì được gửi"));
    assert_eq!(web.turn("s1")["state"], "QUEUED");
    let own = web.pair(&mut mcp, "s1");
    let (message, _, token) = receive(&mut mcp, &own);
    assert!(message.contains("bị từ chối"), "the very request that waited");
    reply(&mut mcp, &token, "xong").unwrap();
    // The host never said what became of it.
    let host = web.host(json!([ask("s2", 'b', text("mất dấu"))]), &[]);
    let pair = taken(&mut mcp, &card);
    posted(&mut mcp, &card, &pair, "unknown");
    host.wait(0, "DELIVERY_UNKNOWN");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(idle(&mut mcp, &card)["pair"], Value::Null, "never a second time");
    let (task, token) = tokens(&pair);
    mcp.call("project_summary", json!({"task_token": task})).unwrap();
    assert_eq!(web.turn("s2")["state"], "STARTED", "it had arrived");
    reply(&mut mcp, &token, "vẫn tới nơi").unwrap();
    host.wait(0, "vẫn tới nơi");
}

#[test]
fn a_carried_request_that_is_called_off_blocks_nothing_and_think_is_never_carried() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let card = carrier(&web, &mut mcp);
    let host = web.host(json!([ask("s1", 'a', text("sẽ bỏ"))]), &[]);
    let pair = taken(&mut mcp, &card);
    posted(&mut mcp, &card, &pair, "accepted");
    drop(host);
    let _host = web.host(json!([ask("s1", 'b', text("tiếp theo"))]), &[]);
    let next = taken(&mut mcp, &card);
    assert!(next["text"].as_str().unwrap().contains("tiếp theo"));
    let (task, token) = tokens(&pair);
    assert!(reply(&mut mcp, &token, "muộn").is_err() && mcp.call("git_diff", json!({"task_token": task})).is_err());
    let mut think = ask("s3", 'c', text("nghĩ kỹ"));
    think["model"] = json!("think");
    let host = web.host(json!([think]), &[]);
    host.wait(0, "bật Think");
    assert_eq!(idle(&mut mcp, &card)["pair"], Value::Null);
    assert_eq!(web.turn("s3")["state"], "QUEUED");
}

#[test]
fn a_closed_opencode_ends_the_work_but_not_the_words() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let host = web.host(json!([ask("s1", 'a', text("đang làm dở"))]), &[]);
    let card = web.pair(&mut mcp, "s1");
    let (_, task, token) = receive(&mut mcp, &card);
    mcp.call("project_summary", json!({"task_token": task})).unwrap();
    drop(host);
    // The card asks on, and so ntl learns that nobody waits.
    until("the end of the turn", || {
        mcp.call("relay_next", json!({"card": card})).unwrap();
        (web.turn("s1")["state"] == "CANCELLED").then_some(())
    });
    assert!(mcp.call("git_diff", json!({"task_token": task})).is_err(), "no work without a user");
    assert_eq!(reply(&mut mcp, &token, "lời còn lại").unwrap()["accepted"], true);
    assert_eq!(reply(&mut mcp, &token, "lời khác"), Err("ID_REUSE".into()));
    let told = web.env.ntl(&["report"]).json["turn"].clone();
    assert_eq!(
        (&told["answer"], &told["late"], &told["answers_this_request"]),
        (&json!("lời còn lại"), &json!(true), &json!(true))
    );
    // The chat is free for the next request.
    let host = web.host(json!([ask("s1", 'b', text("việc sau"))]), &[]);
    let (_, _, token) = receive(&mut mcp, &card);
    reply(&mut mcp, &token, "xong").unwrap();
    host.wait(0, "xong");
}

#[test]
fn a_skill_brings_its_references_only_when_asked_and_only_its_own() {
    let env = Env::ready(&[]);
    let dir = env.dir.join("nguon/dong-goi");
    fs::create_dir_all(dir.join("references")).unwrap();
    let head = "---\nname: dong-goi\ndescription: d\nmetadata:\n  ntl/version: \"1.0.0\"\n  ntl/triggers: \"đóng gói\"\n  ntl/needs: \"read\"\n---\n";
    fs::write(dir.join("SKILL.md"), format!("{head}# Đóng gói\nLàm theo bảng.\n")).unwrap();
    fs::write(dir.join("references/bang.md"), "dòng một\ndòng hai\n").unwrap();
    assert_eq!(env.ntl(&["skills", "add", dir.to_str().unwrap(), "--yes"]).code, 0);
    let pack = |request: &str| env.ntl(&["pack", "--yes", "--channel", "web-mcp", request]).json;
    let mut mcp = Mcp::start(&env);
    let task = pack("đóng gói calc.py");
    let packet = fs::read_to_string(task["packet"].as_str().unwrap()).unwrap();
    assert!(packet.contains("skill:references/bang.md") && !packet.contains("dòng một"), "named, not sent");
    let read = |mcp: &mut Mcp, token: &str, path: &str| {
        mcp.call("read_slice", json!({"task_token": token, "path": path, "line_count": 1}))
    };
    let token = common::token(&task);
    let got = read(&mut mcp, &token, "skill:references/bang.md").unwrap();
    assert_eq!((&got["text"], &got["next_line"]), (&json!("dòng một\n"), &json!(2)));
    for path in ["skill:SKILL.md", "skill:references/../SKILL.md", "skill:../calc.py", "skill:/etc/hostname", "skill:"] {
        assert_eq!(read(&mut mcp, &token, path), Err("NOT_FOUND".into()), "{path}");
    }
    // Changed behind the user's back: nothing of it is handed out.
    fs::write(env.dir.join("config/ntl/skills/dong-goi/references/bang.md"), "khác").unwrap();
    assert_eq!(read(&mut mcp, &token, "skill:references/bang.md"), Err("NOT_FOUND".into()));
    env.ntl(&["cancel"]);
    let other = common::token(&pack("sửa lỗi trong calc.py"));
    assert_eq!(read(&mut mcp, &other, "skill:references/bang.md"), Err("NOT_FOUND".into()), "another request's skill");
    mcp.close();
}

/// The hunk that puts another line in place of the one `return` of calc.py.
fn returns(text: &str, to: &str) -> String {
    let lines: Vec<_> = text.lines().collect();
    let at = lines.iter().position(|l| l.trim().starts_with("return")).unwrap();
    format!("@@ -{at},2 +{at},2 @@\n {}\n-{}\n+    {to}\n", lines[at - 1], lines[at])
}

#[test]
fn a_first_patch_that_fails_is_followed_by_one_that_works_in_the_same_task() {
    let env = Env::ready(&["--write", "auto"]);
    let task = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa lỗi trong calc.py"]).json;
    let token = common::token(&task);
    let mut mcp = Mcp::start(&env);
    let source = PathBuf::from(task["worktree"].as_str().map_or_else(|| env.worktree().display().to_string(), str::to_string));
    let mut n = 0;
    let mut round = |mcp: &mut Mcp, to: &str| -> Result<String, String> {
        n += 1;
        let text = fs::read_to_string(source.join("calc.py")).unwrap();
        let (old, diff) = (sha(text.as_bytes()), returns(&text, to));
        let changes = json!([{"path": "calc.py", "old_sha256": old, "diff": diff}]);
        let patch = mcp.call(
            "propose_patch",
            json!({"task_token": token, "request_id": format!("p{n}"), "summary": "s", "changes": changes}),
        )?;
        let apply = json!({"task_token": token, "request_id": format!("a{n}"), "patch_sha256": patch["patch_sha256"]});
        mcp.call("apply_approved_patch", apply)?;
        let test = json!({"task_token": token, "request_id": format!("t{n}"), "test_id": "unit"});
        Ok(mcp.call("run_named_test", test)?["outcome"].as_str().unwrap().into())
    };
    assert_eq!(round(&mut mcp, "return a * b"), Ok("failed".into()));
    assert_eq!(round(&mut mcp, "return a + b"), Ok("passed".into()));
    let report = env.ntl(&["report"]).json;
    assert_eq!((&report["status"], &report["rounds"], &report["task_id"]), (&json!("DONE"), &json!(2), &task["task_id"]));
    // Graded from outside, on the patch alone and not on what the task says of itself.
    env.git(&["apply", report["patch_file"].as_str().unwrap()]);
    let check = "from calc import add; assert add(2, 3) == 5 and add(-1, 1) == 0";
    let grade = Command::new("python3").args(["-c", check]).current_dir(&env.repo).status().unwrap();
    assert!(grade.success());
    mcp.close();
}

#[test]
fn three_rounds_are_all_a_task_gets() {
    let env = Env::ready(&["--write", "auto"]);
    let task = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa lỗi trong calc.py"]).json;
    let token = common::token(&task);
    let mut mcp = Mcp::start(&env);
    let mut last = Ok(json!(null));
    for n in 1..=4 {
        let text = fs::read_to_string(env.worktree().join("calc.py")).unwrap();
        let diff = returns(&text, &format!("return {n}00"));
        let changes = json!([{"path": "calc.py", "old_sha256": sha(text.as_bytes()), "diff": diff}]);
        last = mcp.call(
            "propose_patch",
            json!({"task_token": token, "request_id": format!("p{n}"), "summary": "s", "changes": changes}),
        );
        let Ok(patch) = &last else { break };
        let apply = json!({"task_token": token, "request_id": format!("a{n}"), "patch_sha256": patch["patch_sha256"]});
        last = mcp.call("apply_approved_patch", apply);
        if last.is_err() {
            break;
        }
        let _ = mcp.call("run_named_test", json!({"task_token": token, "request_id": format!("t{n}"), "test_id": "unit"}));
    }
    assert!(last.is_err(), "a fourth patch went in");
    assert_eq!(env.ntl(&["status"]).json["round"], 3);
    mcp.close();
}

#[test]
fn a_card_that_only_asks_about_its_button_does_not_swallow_another_sessions_request() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let card = carrier(&web, &mut mcp);
    let host = web.host(json!([ask("s0", 'a', text("chờ bấm"))]), &[]);
    let turn = until("a turn", || Some(idle(&mut mcp, &card)).filter(|t| t["text"].is_string()));
    mcp.call("relay_sent", json!({"card": card, "turn_id": turn["turn_id"], "outcome": "refused"})).unwrap();
    // The card shows a button now, and asks every other second whether it still holds.
    assert_eq!(idle(&mut mcp, &card)["click"], true);
    drop(host);
    let _next = web.host(json!([ask("s1", 'b', text("của phiên khác"))]), &[]);
    web.queued("s1");
    let answer = until("the button to go", || Some(idle(&mut mcp, &card)).filter(|t| t["click"].is_null()));
    assert_eq!((&answer["turn_id"], &answer["pair"]), (&Value::Null, &Value::Null), "this answer only ends the button");
    assert!(taken(&mut mcp, &card)["text"].as_str().unwrap().contains("của phiên khác"));
}

#[test]
fn a_request_nobody_waits_for_is_not_carried_and_a_silent_carrier_is_reported() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let card = carrier(&web, &mut mcp);
    let host = web.host(json!([ask("s1", 'a', text("đã tắt"))]), &[]);
    web.queued("s1");
    until("an offer", || {
        let offered = web.links().into_iter().find(|l| l["session"] == "s1")?["carry_until"].is_u64();
        offered.then_some(())
    });
    drop(host);
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..2 {
        assert_eq!(idle(&mut mcp, &card)["pair"], Value::Null);
    }
    let host = web.host(json!([ask("s2", 'b', text("thẻ im lặng"))]), &[]);
    taken(&mut mcp, &card);
    host.wait(0, "ĐANG CHỜ ĐOẠN CHAT NHẬN");
    assert_eq!(idle(&mut mcp, &card)["pair"], Value::Null, "and it is not posted again");
}

#[test]
fn two_tries_at_one_request_at_the_same_moment_are_one_turn() {
    let web = Web::new();
    let mut mcp = Mcp::with(&web.env, MOCK, "it");
    let card = carrier(&web, &mut mcp);
    for round in ['a', 'b', 'c'] {
        let before = web.tasks();
        let word = format!("cùng lúc {round}");
        let tries: Vec<_> = (0..3).map(|_| web.host(json!([ask("s0", round, text(&word))]), &[])).collect();
        let (message, _, token) = receive(&mut mcp, &card);
        assert!(message.contains(&word));
        reply(&mut mcp, &token, &format!("trả lời {round}")).unwrap();
        for host in &tries {
            host.wait(0, &format!("trả lời {round}"));
        }
        assert_eq!(idle(&mut mcp, &card)["text"], Value::Null, "one message for all of them");
        assert_eq!(web.tasks(), before, "in the task of the session");
    }
}
