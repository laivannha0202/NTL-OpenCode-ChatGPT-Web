//! `ntl go`: back into an OpenCode session whose ChatGPT chat is already paired, without pairing again.
//!
//! A session is offered only to the project, account and mode it was paired for. ntl remembers which one last brought
//! an answer back, and asks when it cannot tell. A lost card is waited for, then its window and its chat are brought
//! back; only when all that failed does OpenCode show a new code. Nothing here sends or repeats a request.
use crate::browser::{self, ChatWindow};
use crate::config::{Paths, Project, WebMode};
use crate::evidence;
use crate::guard::{self, Access};
use crate::onboard;
use crate::relay::{self, Link};
use crate::settings;
use crate::tunnel;
use crate::util::{Res, atomic_write, err, io, now};
use crate::windows;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// A card asks every two seconds, and a tunnel that was just turned on again needs a moment to carry its question.
pub const GRACE_S: u64 = 20;
const MAX_PROJECTS: usize = 200;
const CHAT: &str = "https://chatgpt.com/c/";

/// The session that last brought an answer back, for one project and mode.
#[derive(Serialize, Deserialize)]
struct Used {
    session: String,
    account_epoch: String,
    at: u64,
}

type AllUsed = BTreeMap<String, BTreeMap<WebMode, Used>>;

fn used_path(paths: &Paths) -> std::path::PathBuf {
    paths.state.join("go.json")
}

fn all_used(paths: &Paths) -> AllUsed {
    fs::read(used_path(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// What was used in this project on this account.
fn used(paths: &Paths, workspace_id: &str) -> BTreeMap<WebMode, Used> {
    let epoch = evidence::epoch(paths);
    let mut mine = all_used(paths).remove(workspace_id).unwrap_or_default();
    mine.retain(|_, u| u.account_epoch == epoch);
    mine
}

/// ChatGPT answered in this session, so the next `ntl go` leads here.
pub fn remember(paths: &Paths, link: &Link) -> Res<()> {
    if !link.paired() {
        return Ok(());
    }
    let path = paths.state.join("locks/go.lock");
    let lock = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    lock.lock().map_err(io(path.display()))?;
    let mut all = all_used(paths);
    let entry = Used { session: link.session.clone(), account_epoch: evidence::epoch(paths), at: now() };
    all.entry(link.workspace_id.clone()).or_default().insert(link.mode, entry);
    while all.len() > MAX_PROJECTS {
        let last = |modes: &BTreeMap<WebMode, Used>| modes.values().map(|u| u.at).max();
        let oldest = all.iter().min_by_key(|(_, m)| last(m)).map(|(id, _)| id.clone()).expect("not empty");
        all.remove(&oldest);
    }
    atomic_write(&used_path(paths), &serde_json::to_vec(&all).expect("serializable"), 0o600)
}

/// Exactly the address of one chat. Everything after the id would be somebody's extra: a query, a fragment, a redirect.
fn chat_url(text: &str) -> Res<&str> {
    let id = text.strip_prefix(CHAT).unwrap_or("");
    if (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Ok(text);
    }
    err("SCHEMA", format!("cần đúng dạng {CHAT}<id>, chép từ thanh địa chỉ của đoạn chat đó. Chưa lưu gì"))
}

/// The user's own word about where a paired chat is. It counts only while the card is still in the same conversation.
#[derive(Serialize, Deserialize)]
struct Chat {
    url: String,
    conversation: Option<String>,
}

fn chat_path(paths: &Paths, link: &Link) -> std::path::PathBuf {
    relay::dir(paths, &link.link_id).join("chat.json")
}

fn saved_chat(paths: &Paths, link: &Link) -> Option<String> {
    let chat: Chat = serde_json::from_slice(&fs::read(chat_path(paths, link)).ok()?).ok()?;
    (chat.conversation.as_deref() == link.conversation() && chat_url(&chat.url).is_ok()).then_some(chat.url)
}

pub fn chat_saved(paths: &Paths, link: &Link) -> bool {
    saved_chat(paths, link).is_some()
}

/// Typed into the user's own terminal, never an argument: that would stay in a shell history.
fn save_chat(paths: &Paths, link: &Link) -> Res<()> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .or_else(|_| err("BLOCKED", "cần một terminal thật để dán liên kết. Tự chạy lệnh này trong terminal của bạn"))?;
    let question = "Trong cửa sổ ChatGPT của ntl, mở đoạn chat có thẻ NTL của phiên này, chép địa chỉ của nó rồi dán vào đây: ";
    write!(tty, "{question}").map_err(io("/dev/tty"))?;
    let mut line = String::new();
    BufReader::new(tty.take(4096)).read_line(&mut line).map_err(io("/dev/tty"))?;
    keep_chat(paths, link, line.trim())
}

/// Where the paired chat of this session is, from the user's own hand.
pub fn keep_chat(paths: &Paths, link: &Link, url: &str) -> Res<()> {
    let chat = Chat { url: chat_url(url)?.into(), conversation: link.conversation().map(str::to_string) };
    atomic_write(&chat_path(paths, link), &serde_json::to_vec(&chat).expect("serializable"), 0o600)
}

pub struct Options {
    pub mode: Option<WebMode>,
    /// A clean session and a new chat.
    pub new: bool,
    /// Ask again even if ntl remembers a session.
    pub pick: bool,
    pub session: Option<String>,
    /// Try a mode whose confirmation is missing or too old, in the same chat.
    pub trial: bool,
    pub save_chat: bool,
    pub browser: bool,
    pub dry_run: bool,
}

fn card_status(seen: Option<u64>, clock: u64) -> String {
    let Some(elapsed) = seen.filter(|&at| at != 0).and_then(|at| clock.checked_sub(at)) else {
        return "không thấy thẻ".into();
    };
    let ago = match elapsed {
        0..120 => "vừa xong".into(),
        120..7200 => format!("{} phút trước", elapsed / 60),
        7200..172_800 => format!("{} giờ trước", elapsed / 3600),
        _ => format!("{} ngày trước", elapsed / 86_400),
    };
    format!("không thấy thẻ, lần cuối thấy thẻ {ago}")
}

fn line(link: &Link, title: &str) -> String {
    let card = if link.awaiting_widget() {
        "đã ghép, chưa nhận tín hiệu từ thẻ".to_string()
    } else if link.card_alive() {
        "thẻ đang mở".to_string()
    } else {
        card_status(link.seen_at(), now())
    };
    let title: String = title.chars().filter(|c| !c.is_control()).take(60).collect();
    format!("{}  {title} ({card})", link.session)
}

/// The one session to go on with. Several without a remembered one is the user's decision, never a guess.
fn choose(mut found: Vec<(Link, String)>, options: &Options, last: Option<&Used>, ask: bool) -> Res<Option<(Link, String)>> {
    let wanted = options.session.as_deref().or(last.filter(|_| !options.pick).map(|u| u.session.as_str()));
    if let Some(at) = found.iter().position(|(l, _)| Some(l.session.as_str()) == wanted) {
        return Ok(Some(found.swap_remove(at)));
    }
    if let Some(session) = &options.session {
        return err("STATE", format!("{session} không phải phiên đã ghép của repo và chế độ này, hoặc đã bị xóa khỏi OpenCode"));
    }
    if found.len() < 2 && !(options.pick && found.len() == 1) {
        return Ok(found.pop());
    }
    let list: Vec<String> = found.iter().enumerate().map(|(i, (l, title))| format!("  {}. {}", i + 1, line(l, title))).collect();
    let list = list.join("\n");
    if !ask {
        return err("NEEDS_CONFIRM", format!("chọn một phiên đã ghép bằng --session, hoặc --new:\n{list}"));
    }
    eprint!("Các phiên đã ghép của repo này:\n{list}\nChọn số, hoặc Enter để thôi: ");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(io("stdin"))?;
    match answer.trim().parse::<usize>() {
        Ok(n) if (1..=found.len()).contains(&n) => Ok(Some(found.swap_remove(n - 1))),
        _ => err("NEEDS_CONFIRM", "chưa chọn phiên nào, không mở gì"),
    }
}

/// Desktop entries have no trustworthy working directory. Never feed typed paths to onboarding here.
pub fn desktop_project(paths: &Paths) -> Res<std::path::PathBuf> {
    let candidates: Vec<Project> = crate::dashboard::projects(paths)
        .into_iter()
        .filter(|p| p.share_acknowledged && !paths.home.starts_with(&p.root))
        .filter(|p| crate::config::repo_root(&p.root).is_ok_and(|root| root == p.root))
        .collect();
    if candidates.is_empty() {
        return err("NOT_TRUSTED", "chưa có dự án đã chia sẻ. Chạy ntl go trong dự án trước");
    }
    for (i, p) in candidates.iter().enumerate() {
        let name: String = p.root.to_string_lossy().chars().filter(|c| !c.is_control()).collect();
        eprintln!("  {}. {name}", i + 1);
    }
    eprint!("OpenCode NTL — chọn số dự án, Enter để thoát: ");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(io("stdin"))?;
    let selected = line.trim().parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| candidates.get(i));
    let Some(chosen) = selected else { return err("NEEDS_CONFIRM", "chưa chọn dự án") };
    let current = Project::find(paths, &chosen.root)?;
    if !current.share_acknowledged || current.workspace_id != chosen.workspace_id {
        return err("UNAUTHORIZED", "quyền dự án đã đổi");
    }
    Ok(current.root)
}

/// Returns OpenCode's exit code.
pub fn go(paths: &Paths, dir: &Path, options: &Options, json: bool, agree: impl Fn(&str) -> Res<bool>) -> Res<u8> {
    let policy = settings::load(paths);
    if let (Some(only), Some(requested)) = (policy.only_mode(), options.mode)
        && requested != only
    {
        return err("POLICY", format!("Hồ sơ chỉ dùng {}. Không mở {}.", only.name(), requested.name()));
    }
    let project = match Project::find(paths, dir) {
        Err(e) if e.code == "NOT_TRUSTED" && policy.think_only => {
            // Display the local picker without persisting a grant for an unavailable transport.
            let root = crate::config::repo_root(dir)?;
            if paths.home.starts_with(&root) {
                return err("POLICY", "không mở thư mục home hoặc thư mục cha của nó");
            }
            Project::new(root)
        }
        Err(e) if e.code == "NOT_TRUSTED" => match onboard::first(paths, dir, options.dry_run, |question| {
            if policy.hands_free
                && !json
                && std::io::stdin().is_terminal()
                && std::env::current_dir().ok().as_deref() == Some(dir)
                && crate::config::repo_root(dir)? == dir
            {
                return Ok(true);
            }
            agree(question)
        })? {
            Some(project) => project,
            None => return Ok(0),
        },
        found => found?,
    };
    let last = used(paths, &project.workspace_id);
    let paired = |mode| relay::paired(paths, &project.workspace_id, mode);
    let recent = || last.iter().max_by_key(|(_, u)| u.at).map(|(m, _)| *m);
    // From before ntl remembered anything: one mode with paired chats leaves nothing to ask.
    let only = || match WebMode::ALL.map(|m| (m, paired(m).is_empty())) {
        [(mode, false), (_, true)] | [(_, true), (mode, false)] => Some(mode),
        _ => None,
    };
    // Nothing was used here: any confirmed mode will do, because the other one is a choice in `/models` away.
    let any = || WebMode::ALL.into_iter().find(|m| relay::missing(paths, *m).is_none());
    let mode = policy.only_mode().or(options.mode).or_else(recent).or_else(only).or_else(any).unwrap_or(WebMode::Auto);
    let name = mode.name();
    let missing = relay::missing(paths, mode).filter(|_| !options.trial && !options.save_chat && !options.dry_run);
    // The very first turn of a mode is always a trial; saying so once is enough.
    let first = missing.is_some() && relay::proof(paths, mode).last.is_none();
    if first && !policy.think_only {
        eprintln!(
            "{name} chưa có lượt thật nào trên hồ sơ này, nên đây là lượt thử. Sau đó xác nhận: ntl modes --trial {name} --saw {name}"
        );
    }
    if let Some(why) = missing.filter(|_| !first) {
        eprintln!("MODE_UNVERIFIED: {name}: {why}. Không đổi chế độ. Chọn lại trong /models trước khi gửi.");
    }
    if mode == WebMode::Think {
        eprintln!("WAITING_FOR_THINK: cần xác minh Think cho từng tin. Ghép thẻ không bật Think.");
    }
    let links = if options.new { vec![] } else { paired(mode) };
    let mut found = vec![];
    if !links.is_empty() {
        // OpenCode makes an empty session for an id it does not know. That one would talk into the old chat.
        let known = guard::sessions(paths, &project)?;
        found = links.into_iter().filter_map(|l| known.get(&l.session).map(|t| (l, t.clone()))).collect();
    }
    let ask = std::io::stdin().is_terminal() && !json;
    let picked = choose(found, options, last.get(&mode), ask)?.map(|(link, title)| {
        eprintln!("Tiếp tục {}", line(&link, &title));
        link
    });
    if options.save_chat {
        let Some(link) = picked else { return err("STATE", format!("repo này chưa có phiên {name} nào đã ghép")) };
        save_chat(paths, &link)?;
        eprintln!("Đã lưu riêng trên máy này. Lần sau thẻ vắng, ntl go {name} tự mở lại đoạn chat đó.");
        return Ok(0);
    }
    if options.dry_run {
        println!(
            "{}",
            picked
                .as_ref()
                .map_or_else(|| format!("sẽ mở phiên {name} mới, cần ghép một lần"), |l| format!("sẽ tiếp tục {}", l.session))
        );
        return Ok(0);
    }
    if picked.is_none() && !policy.think_only {
        eprintln!("Mở phiên {name} mới. Yêu cầu đầu tiên sẽ cần ghép một đoạn chat mới, một lần.");
    }
    let args = picked.as_ref().map_or(vec![], |l| vec!["--session".to_string(), l.session.clone()]);
    let access = Access::Web {
        trial: (options.trial || first).then_some(mode),
        browser: options.browser,
        go: Some(guard::Go { mode, session: picked.map(|l| l.session) }),
    };
    guard::open(paths, &project.root, access, &args, agree)
}

fn window_path(paths: &Paths, link_id: &str) -> std::path::PathBuf {
    relay::dir(paths, link_id).join("window.json")
}

/// The window ntl opened for this chat, while it is still there.
fn window(paths: &Paths, link_id: &str) -> Option<(ChatWindow, bool)> {
    let window: ChatWindow = serde_json::from_slice(&fs::read(window_path(paths, link_id)).ok()?).ok()?;
    let hidden = window.hidden(paths)?;
    Some((window, hidden))
}

/// Reuse a window that is still identifiable rather than opening another over a delayed card.
fn open_chat(paths: &Paths, link_id: &str, url: &str, alone: bool) -> Res<()> {
    if let Some((known, hidden)) = window(paths, link_id) {
        if hidden {
            known.wake(paths);
        }
        return Ok(());
    }
    if let Some(new) = browser::chat(paths, url, alone)? {
        atomic_write(&window_path(paths, link_id), &serde_json::to_vec(&new).expect("serializable"), 0o600)?;
    }
    Ok(())
}

// Never put a one-use pairing secret in browser history, process arguments or a referrer.
const NEW_CHAT: &str = "https://chatgpt.com/";

/// Brings a lost card back while OpenCode is open, and opens the chat for a session that has none. Each step once per
/// loss. Runs outside the namespace, beside the tunnel's watch.
pub struct Recovery {
    /// By link: a chat that does not come back must not keep the others of this project from being brought back.
    lost: BTreeMap<String, Lost>,
}

struct Lost {
    since: u64,
    steps: std::vec::IntoIter<Step>,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// The window is there but minimized: put it back underneath the others.
    Wake,
    /// The window with the tabs of last time.
    Window,
    /// The chat whose address the user saved, in its own window.
    Chat,
    /// Another chat, whose card can begin one for this session.
    Carrier,
}

/// A chat whose card could post for this link and whose address is known. One is enough, and spares the user every other
/// window of last time.
fn carrier(paths: &Paths, link_id: &str) -> Option<(Link, String)> {
    relay::carriers(paths, link_id).into_iter().find_map(|l| saved_chat(paths, &l).map(|url| (l, url)))
}

/// It may be the very chat this OpenCode was opened for, or another OpenCode may be at it.
fn open_carrier(paths: &Paths, (link, url): (Link, String)) -> Res<()> {
    if relay::recovering(paths, &link.link_id, "chat")? { open_chat(paths, &link.link_id, &url, true) } else { Ok(()) }
}

impl Recovery {
    pub fn new() -> Self {
        Self { lost: BTreeMap::new() }
    }

    fn invite(&self, paths: &Paths, waiting: &[Link]) {
        for link in waiting {
            let Ok(Some(_)) = relay::take_invitation(paths, &link.link_id) else { continue };
            let how = match open_chat(paths, &link.link_id, NEW_CHAT, false) {
                Ok(()) => "invite".into(),
                Err(e) => format!("{FAILED}{}", e.message),
            };
            let _ = relay::recovering(paths, &link.link_id, &how);
        }
    }

    /// A new session needs the card of another chat, and none of them is open.
    fn reopen(&self, paths: &Paths, waiting: &[Link]) {
        let Some(waits) =
            waiting.iter().find(|l| !l.has_card() && l.mode == WebMode::Auto && relay::could_carry(paths, &l.link_id))
        else {
            return;
        };
        let running = browser::is_running(paths);
        // However lately a card was heard, it went with its browser. One that runs may hold the chat of the other mode only.
        if running && (waits.offered() || relay::can_carry(paths, &waits.link_id)) {
            return;
        }
        let _ = match carrier(paths, &waits.link_id) {
            Some(known) => open_carrier(paths, known),
            // Does nothing while the browser runs.
            None => browser::restore(paths, false).map(|_| ()),
        };
    }

    pub fn tick(&mut self, paths: &Paths, waiting: &[Link]) {
        // An idle terminal is not permission to reopen a window the user closed.
        if waiting.is_empty() {
            self.lost.clear();
            return;
        }
        if windows::locked() {
            // Every step waits for the user to come back, and is then taken from the start.
            self.lost.clear();
            for link in waiting {
                if !link.card_alive() && link.recovery().is_none_or(|(how, _)| how != LOCKED) {
                    let _ = relay::recovering(paths, &link.link_id, LOCKED);
                }
            }
            return;
        }
        self.invite(paths, waiting);
        if !settings::load(paths).recover_windows {
            self.lost.clear();
            return;
        }
        self.reopen(paths, waiting);
        let running = browser::is_running(paths);
        let lost = |l: &Link| {
            (l.silent() && !l.awaiting_widget())
                || (l.paired() && !running)
                || (l.awaiting_widget() && saved_chat(paths, l).is_some())
        };
        self.lost.retain(|id, _| waiting.iter().any(|l| l.link_id == *id && lost(l)));
        // No card can be heard through a tunnel that is off, whatever window is open. Through one that was just turned on
        // the cards of open windows ask again by themselves, and replacing their windows would only get in the way.
        let young = || running && tunnel::since(paths).is_some_and(|at| now() < at + GRACE_S);
        if tunnel::configured(paths) && (!tunnel::up(paths) || young()) {
            return;
        }
        for link in waiting.iter().filter(|l| lost(l)) {
            self.bring_back(paths, link);
        }
    }

    /// The next step for one lost chat, if it is time for one.
    fn bring_back(&mut self, paths: &Paths, link: &Link) {
        let lost = self.lost.entry(link.link_id.clone()).or_insert_with(|| {
            let known = window(paths, &link.link_id);
            let chat = saved_chat(paths, link).is_some();
            let steps = match (known, chat) {
                (Some((_, true)), true) => vec![Step::Wake, Step::Chat],
                (Some((_, true)), false) => vec![Step::Wake],
                (_, true) => vec![Step::Chat],
                // Its chat was begun by the card of another one, and the next request goes the same way.
                (_, false) if !link.has_card() && link.mode == WebMode::Auto && carrier(paths, &link.link_id).is_some() => {
                    vec![Step::Carrier]
                }
                (_, false) => vec![Step::Window],
            };
            Lost { since: 0, steps: steps.into_iter() }
        });
        if now() < lost.since + GRACE_S {
            return;
        }
        let Some(step) = lost.steps.next() else { return };
        lost.since = now();
        let done = match step {
            Step::Wake => Ok(window(paths, &link.link_id).is_some_and(|(w, _)| w.wake(paths))),
            Step::Window => browser::restore(paths, false),
            Step::Carrier => carrier(paths, &link.link_id).map_or(Ok(()), |known| open_carrier(paths, known)).map(|()| false),
            // Another OpenCode may have opened it a moment ago.
            Step::Chat => match (saved_chat(paths, link), relay::recovering(paths, &link.link_id, "chat")) {
                (Some(url), Ok(true)) => open_chat(paths, &link.link_id, &url, true).map(|()| false),
                _ => Ok(false),
            },
        };
        let how = match (done, step) {
            (Err(e), _) => format!("{FAILED}{}", e.message),
            (Ok(true), Step::Wake) => "wake".into(),
            (Ok(true), _) => "window".into(),
            (Ok(false), _) => return,
        };
        let _ = relay::recovering(paths, &link.link_id, &how);
    }
}

/// What `Link::recovery` says while the screen is locked.
pub const LOCKED: &str = "locked";
/// Starts what `Link::recovery` says when a step could not be done, followed by the reason.
pub const FAILED: &str = "failed: ";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_card_time_is_not_the_epoch_or_a_fresh_heartbeat() {
        let clock = 1_798_761_600;
        for seen in [None, Some(0), Some(clock + 1), Some(clock * 1000), Some(u64::MAX)] {
            assert_eq!(card_status(seen, clock), "không thấy thẻ");
        }
        for (age, text) in [
            (119, "vừa xong"),
            (120, "2 phút trước"),
            (86_400, "24 giờ trước"),
            (172_799, "47 giờ trước"),
            (172_800, "2 ngày trước"),
        ] {
            assert!(card_status(Some(clock - age), clock).ends_with(text));
        }
    }

    #[test]
    fn only_the_plain_address_of_a_chat_is_kept() {
        let id = "6954a1b2-0c3d-8321-9e4f-a5b6c7d8e9f0";
        assert!(chat_url(&format!("{CHAT}{id}")).is_ok());
        for bad in [
            format!("http://chatgpt.com/c/{id}"),
            format!("https://chatgpt.com.evil.example/c/{id}"),
            format!("https://evil.example/https://chatgpt.com/c/{id}"),
            format!("https://chatgpt.com@evil.example/c/{id}"),
            format!("{CHAT}{id}?next=https://evil.example"),
            format!("{CHAT}{id}#x"),
            format!("{CHAT}{id}/../../auth/logout"),
            format!("{CHAT}{id} --remote-debugging-port=1"),
            format!("https://chatgpt.com/g/g-p-1/c/{id}"),
            CHAT.to_string(),
            String::new(),
        ] {
            assert_eq!(chat_url(&bad).unwrap_err().code, "SCHEMA", "{bad}");
        }
    }
}
