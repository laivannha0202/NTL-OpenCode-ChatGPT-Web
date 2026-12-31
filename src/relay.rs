//! One OpenCode session and mode tied to one ChatGPT chat, and the single turn in flight between them.
//!
//! The chat shows an ntl card (an MCP App). The card asks for the next request, posts it with `ui/message`, and
//! ChatGPT hands its answer back by calling `submit_reply`. Two processes meet in one file: `ntl web-host` beside
//! OpenCode and `ntl mcp serve --web` behind the tunnel. A card gets a request once. Only a request the chat refused is
//! handed out again, and then only for the user's own click, so no crash, reload or second card can post it twice.
use crate::config::{Paths, WebMode};
use crate::evidence;
use crate::policy;
use crate::resume;
use crate::settings;
use crate::util::{NtlError, Res, atomic_write, clip, err, io, now, now_ms, private_dir, random_hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// tunnel-client passes one request at a time to a stdio server, so a waiting card holds up every other tool. Short
/// while idle, and no wait at all while ChatGPT works on a turn.
const IDLE_WAIT: Duration = Duration::from_millis(1500);
const TICK: Duration = Duration::from_millis(100);
/// A browser lets a hidden tab run its timers once a minute. Longer silence means the tab is gone.
const CARD_SILENT_S: u64 = 90;
/// ChatGPT goes on writing after it opened the card, once for 23 seconds, and refuses a message meanwhile. Waiting here, once
/// per chat, saves the user the click that a refusal costs.
const SETTLES_S: u64 = 25;
/// A card in charge asks every few seconds. After this long another one of the same chat steps in.
const QUIET_S: u64 = 10;
const SPARE_CARDS: usize = 8;
/// How long another chat's card has to take up a request for a new chat, and then the new chat to call back. After that
/// a window with the line in its input box is opened instead.
const LAUNCH_TAKE_S: u64 = 15;
/// The same when the page that is to take it is only being opened.
const HOME_OPENS_S: u64 = 45;
const LAUNCH_POST_S: u64 = 60;
pub const TURN_TTL_S: u64 = 1500;
/// ChatGPT calling tools for a turn is progress, and keeps it open this much longer, up to `TURN_MAX_S` in all.
const ACTIVE_S: u64 = 900;
/// No longer than a task token lives.
const TURN_MAX_S: u64 = 3600;
/// How long an answer stays on this machine to be read again or built on.
const KEPT_ANSWER_S: u64 = 7 * 24 * 3600;
const MAX_ANSWER: usize = 256 * 1024;
const KEPT_LINKS: usize = 100;
/// How long after a turn the user may still say which mode it ran in.
const ATTEST_S: u64 = 1800;
/// How long that word keeps a model in `/models`. The site may change what an account gets, so it does not last.
pub const CONFIRMED_TTL_S: u64 = 7 * 24 * 3600;
/// Small steps of the system clock are normal. A record from further ahead means the clock went back.
const SKEW: u64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TurnState {
    /// Waiting for the card.
    Queued,
    /// Handed to the card, which has not said yet what the chat did with it.
    Delivered,
    /// The chat took the message. That is not an answer, and not even a start.
    Sent,
    /// ChatGPT called a tool with this turn's task token, so it is working on the message.
    Started,
    /// The chat refused an automatic message; the card shows a button for the user.
    NeedsClick,
    /// The card lost track before the chat said anything. Never posted again.
    DeliveryUnknown,
    Answered,
    /// The work is done and green on this machine, and ChatGPT's own words never came. They still may.
    ReplyMissing,
    /// The user called it off.
    Cancelled,
    /// Its time ran out.
    Expired,
}

impl TurnState {
    fn open(self) -> bool {
        !matches!(self, Self::Answered | Self::ReplyMissing | Self::Cancelled | Self::Expired)
    }

    /// ChatGPT may be writing because of this turn.
    fn maybe_running(self) -> bool {
        matches!(self, Self::Delivered | Self::Sent | Self::Started | Self::DeliveryUnknown)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    /// Identifies the request, so OpenCode repeating it after a dropped connection joins the same turn.
    key: String,
    pub state: TurnState,
    /// Dropped as soon as the chat took it or nobody can tell.
    text: Option<String>,
    token_sha256: String,
    pub task_id: String,
    pub deadline: u64,
    pub answer: Option<String>,
    answer_sha256: Option<String>,
    /// Each state and when it began, in milliseconds.
    #[serde(default)]
    trail: Vec<(TurnState, u64)>,
    /// The load of the card's page this turn was handed to.
    #[serde(default)]
    view: Option<String>,
    /// The card it was handed to, by the hash of its secret.
    #[serde(default)]
    card: Option<String>,
    /// What went with the request, in the order ChatGPT was told: id, name, kind, size and where it came from.
    #[serde(default)]
    pub files: Vec<Value>,
    /// Ids of `files` that ChatGPT really opened during this turn.
    #[serde(default)]
    pub viewed: Vec<String>,
}

/// The last answer ChatGPT handed in for a link, kept apart from the turn: a later request that is called off must not
/// take it away.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Kept {
    pub turn_id: String,
    pub task_id: String,
    pub at: u64,
    pub text: String,
    /// It came after OpenCode had stopped waiting for it.
    pub late: bool,
    /// When it was written to OpenCode's connection. `None`: the user has not seen it there.
    pub shown_at: Option<u64>,
}

impl Turn {
    fn open(&self) -> bool {
        self.state.open() && now() < self.deadline
    }

    /// When it entered its present state, in seconds.
    pub fn changed_at(&self) -> u64 {
        self.trail.last().map_or(0, |(_, at)| at / 1000)
    }

    fn began_at(&self) -> u64 {
        self.trail.first().map_or(0, |(_, at)| at / 1000)
    }

    fn enter(&mut self, state: TurnState) {
        self.state = state;
        self.trail.push((state, now_ms()));
        if !matches!(state, TurnState::Queued | TurnState::Delivered | TurnState::NeedsClick) {
            self.text = None;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Card {
    secret_sha256: String,
    mock: bool,
    seen_at: u64,
    #[serde(default)]
    opened_at: u64,
    #[serde(default)]
    conversation: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    /// The page said its window is minimized or its tab is in the back.
    #[serde(default)]
    hidden: bool,
    /// Its host says that an app may begin a new chat.
    #[serde(default)]
    begins_chats: bool,
}

/// A new chat that a card of another chat of this account was asked to begin, through `ui/message` with `target: "new"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Launch {
    /// Any idle card may take it.
    Offered,
    /// One card has it. No other gets it, so at most one chat begins.
    Taken,
    /// The host said that it posted the line.
    Posted,
}

/// A turn cancelled here while ChatGPT may still be writing. Nobody can stop ChatGPT from outside.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Stopping {
    turn_id: String,
    token_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Link {
    schema_version: u32,
    pub link_id: String,
    pub workspace_id: String,
    pub session: String,
    pub mode: WebMode,
    created_at: u64,
    account_epoch: String,
    /// Opens one card in one chat, once. Replaced each time it is shown to the user, empty after its use.
    code_sha256: String,
    #[serde(default)]
    code_at: Option<u64>,
    /// The code itself while nobody used it, so that the window ntl opens and the line OpenCode shows are one offer.
    #[serde(default)]
    invite: Option<String>,
    #[serde(default)]
    invite_window: bool,
    #[serde(default)]
    launch: Option<(Launch, u64)>,
    card: Option<Card>,
    /// Shown with the last answer, at the end of the chat, where a page that is loaded again opens. Joins the others
    /// with its first question, because a host may never show it.
    #[serde(default)]
    next_card: Option<Card>,
    /// Earlier cards of the same chat. The host drops a card that is out of view for some minutes, so whichever is still
    /// in view goes on in place of `card`.
    #[serde(default)]
    spare_cards: Vec<Card>,
    pub turn: Option<Turn>,
    /// While set, the chat may be busy and gets nothing new.
    #[serde(default)]
    stopping: Option<Stopping>,
    /// What ntl last did to bring the card back, and when.
    #[serde(default)]
    recovery: Option<(String, u64)>,
    #[serde(default)]
    last_answer: Option<Kept>,
}

impl Link {
    /// ChatGPT's last answer in this chat, while it is kept.
    pub fn last_answer(&self) -> Option<&Kept> {
        self.last_answer.as_ref().filter(|a| now() < a.at + KEPT_ANSWER_S)
    }
    pub fn card_alive(&self) -> bool {
        self.card.as_ref().is_some_and(|c| now() < c.seen_at + CARD_SILENT_S)
    }

    /// A real chat has had this link's card. It may be closed now.
    pub fn paired(&self) -> bool {
        self.card.as_ref().is_some_and(|c| !c.mock)
    }

    pub fn has_card(&self) -> bool {
        self.card.is_some()
    }

    pub fn seen_at(&self) -> Option<u64> {
        self.card.as_ref().map(|c| c.seen_at)
    }

    pub fn conversation(&self) -> Option<&str> {
        self.card.as_ref().and_then(|c| c.conversation.as_deref())
    }

    pub fn code_used(&self) -> bool {
        self.code_sha256.is_empty()
    }

    /// The code nobody has used yet, unless it is too old.
    pub fn invite(&self) -> Option<&str> {
        self.invite.as_deref().filter(|_| self.code_at.is_some_and(|at| now() < at + TURN_TTL_S))
    }

    /// The page that last asked said it is not in view.
    pub fn hidden(&self) -> bool {
        self.card.as_ref().is_some_and(|c| c.hidden)
    }

    pub fn recovery(&self) -> Option<(&str, u64)> {
        self.recovery.as_ref().map(|(how, at)| (how.as_str(), *at))
    }

    /// The card has not been heard for longer than a tab may stay quiet, or not since a request began to wait for it.
    /// The second catches a machine that slept for less than the first.
    pub fn silent(&self) -> bool {
        let waits = self.turn.as_ref().filter(|t| t.open() && t.state == TurnState::Queued).and_then(|t| t.trail.last());
        let unheard = |at: u64| now() >= at + resume::GRACE_S && self.seen_at().is_some_and(|seen| seen < at);
        self.has_card() && !self.chat_may_be_busy() && (!self.card_alive() || waits.is_some_and(|(_, ms)| unheard(ms / 1000)))
    }

    pub fn chat_may_be_busy(&self) -> bool {
        self.stopping.is_some()
    }

    /// Whether this secret belongs to a card of this chat, and makes that card the one in charge if the one before it
    /// has gone quiet or is older. Every card posts to the same chat, so it does not matter which one does.
    fn admit(&mut self, secret_sha256: &str) -> Option<bool> {
        let is = |c: &Card| c.secret_sha256 == secret_sha256;
        let turn_over = |link: &mut Self, new: Card| {
            link.spare_cards.extend(link.card.replace(new));
            let many = link.spare_cards.len().saturating_sub(SPARE_CARDS);
            link.spare_cards.drain(..many);
        };
        if self.next_card.as_ref().is_some_and(is) {
            let next = self.next_card.take().expect("checked above");
            turn_over(self, next);
        } else if let Some(at) = self.spare_cards.iter().position(is) {
            if self.card.as_ref().is_some_and(|c| now() < c.seen_at + QUIET_S) {
                return Some(false);
            }
            let spare = self.spare_cards.remove(at);
            turn_over(self, spare);
        }
        self.card.as_ref().is_some_and(is).then_some(true)
    }
}

/// Who called a tool. ChatGPT documents `openai/session` as an anonymous id of the conversation and `openai/subject` as
/// one of the user. Kept as hashes, and only compared; their absence decides nothing.
#[derive(Debug, Default, Clone)]
pub struct Caller {
    pub mock: bool,
    pub conversation: Option<String>,
    pub subject: Option<String>,
}

/// Everything one real turn was tied to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Round {
    turn_id: String,
    link_id: String,
    workspace_id: String,
    session: String,
    task_id: String,
    card: String,
    conversation: Option<String>,
    subject: Option<String>,
    pub answered_at: u64,
}

/// The user's word about the mode of exactly one round.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Confirmed {
    round: Round,
    pub seen: WebMode,
    pub at: u64,
}

/// What has really happened with one mode on this account.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Proof {
    account_epoch: String,
    /// The last turn that came from OpenCode and whose answer ChatGPT returned.
    pub last: Option<Round>,
    /// Stays with the round it was given for; a later round neither uses nor renews it.
    pub confirmed: Option<Confirmed>,
    /// A task whose patch and green test came through the same way.
    pub task_done_at: Option<u64>,
}

impl Proof {
    /// Why this mode may not be offered right now, if it may not.
    fn why_not(&self, mode: WebMode, now: u64) -> Option<&'static str> {
        if self.last.is_none() {
            return Some("chưa có lượt thật nào đi và về");
        }
        let Some(c) = &self.confirmed else { return Some("bạn chưa xác nhận chế độ đã thấy") };
        if c.seen != mode {
            return Some("lượt thử đã chạy ở chế độ khác");
        }
        if c.at > now + SKEW || c.round.answered_at > c.at + SKEW {
            return Some("đồng hồ máy đã lùi, không xác định được thời hạn");
        }
        (now >= c.at + CONFIRMED_TTL_S).then_some("lời xác nhận chế độ đã quá 7 ngày")
    }
}

fn links_dir(paths: &Paths) -> PathBuf {
    paths.state.join("relay")
}

pub fn dir(paths: &Paths, id: &str) -> PathBuf {
    links_dir(paths).join(id)
}

fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn open_lock(path: &Path) -> Res<File> {
    OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path).map_err(io(path.display()))
}

pub fn load(paths: &Paths, id: &str) -> Option<Link> {
    let link: Link = serde_json::from_slice(&fs::read(dir(paths, id).join("link.json")).ok()?).ok()?;
    (link.schema_version == 1 && link.account_epoch == evidence::epoch(paths)).then_some(link)
}

fn save(paths: &Paths, link: &Link) -> Res<()> {
    let bytes = serde_json::to_vec(link).expect("serializable");
    atomic_write(&dir(paths, &link.link_id).join("link.json"), &bytes, 0o600)
}

/// Read, decide and write under the link's lock. `change` returns whether to write.
fn update<T>(paths: &Paths, id: &str, change: impl FnOnce(&mut Link) -> Res<(bool, T)>) -> Res<T> {
    let gone = || err("UNAUTHORIZED", "mã này không còn dùng được. Xem mã mới trong OpenCode");
    if !valid_id(id) || !dir(paths, id).is_dir() {
        return gone();
    }
    let path = dir(paths, id).join("lock");
    let lock = open_lock(&path)?;
    lock.lock().map_err(io(path.display()))?;
    let Some(mut link) = load(paths, id) else { return gone() };
    let (changed, out) = change(&mut link)?;
    if changed {
        save(paths, &link)?;
    }
    Ok(out)
}

pub fn all(paths: &Paths) -> Vec<Link> {
    let entries = fs::read_dir(links_dir(paths)).into_iter().flatten().flatten();
    entries.filter_map(|e| load(paths, e.file_name().to_str()?)).collect()
}

/// Whether ChatGPT may reach this workspace through a server that serves every relay.
pub fn serves(paths: &Paths, workspace_id: &str) -> bool {
    all(paths).iter().any(|l| l.workspace_id == workspace_id)
}

/// Sessions of this project and mode that a real chat was paired with on this account, last heard first.
pub fn paired(paths: &Paths, workspace_id: &str, mode: WebMode) -> Vec<Link> {
    let mut links = all(paths);
    links.retain(|l| l.workspace_id == workspace_id && l.mode == mode && l.paired());
    links.sort_by_key(|l| std::cmp::Reverse(l.seen_at()));
    links
}

/// The paired link of this session that was heard last.
pub fn latest(paths: &Paths, workspace_id: &str, session: &str) -> Option<Link> {
    let mine = |mode| paired(paths, workspace_id, mode).into_iter().find(|l| l.session == session);
    [WebMode::Auto, WebMode::Think].into_iter().filter_map(mine).max_by_key(Link::seen_at)
}

/// Whether any project has a request under way.
pub fn any_busy(paths: &Paths) -> bool {
    all(paths).iter().any(busy)
}

/// The code of a link that wants a window, for the one process that is to open it.
pub fn take_invitation(paths: &Paths, link_id: &str) -> Res<Option<String>> {
    if !load(paths, link_id).is_some_and(|l| l.invite_window) {
        return Ok(None);
    }
    update(paths, link_id, |link| {
        let wanted = std::mem::take(&mut link.invite_window);
        link.launch = None;
        Ok((wanted, link.invite().filter(|_| wanted).map(str::to_string)))
    })
}

/// The page of the app itself, which belongs to no chat. It can do one thing: begin a chat for a session that waits.
#[derive(Serialize, Deserialize)]
struct Home {
    secret_sha256: String,
    account_epoch: String,
    seen_at: u64,
    begins_chats: bool,
}

/// Stands where a card's token has the id of its link.
const HOME: &str = "0000000000000000";

fn home_path(paths: &Paths) -> PathBuf {
    paths.state.join("home.json")
}

fn home(paths: &Paths) -> Option<Home> {
    let home: Home = serde_json::from_slice(&fs::read(home_path(paths)).ok()?).ok()?;
    (home.account_epoch == evidence::epoch(paths)).then_some(home)
}

/// Held from reading the page's record to writing it, so a page that is on its way out cannot undo a new one.
fn home_lock(paths: &Paths) -> Res<File> {
    let path = paths.state.join("locks/home.lock");
    let lock = open_lock(&path)?;
    lock.lock().map_err(io(path.display()))?;
    Ok(lock)
}

fn save_home(paths: &Paths, home: &Home) -> Res<()> {
    atomic_write(&home_path(paths), &serde_json::to_vec(home).expect("serializable"), 0o600)
}

/// The user, or ntl by its address, opened the page. The one before it stops working.
pub fn open_home(paths: &Paths) -> Res<String> {
    let secret = random_hex(16)?;
    let (secret_sha256, account_epoch) = (sha256(secret.as_bytes()), evidence::epoch(paths));
    let _lock = home_lock(paths)?;
    save_home(paths, &Home { secret_sha256, account_epoch, seen_at: now(), begins_chats: false })?;
    Ok(format!("{HOME}.{secret}"))
}

/// Whether that page is there and can begin a chat.
fn home_ready(paths: &Paths) -> bool {
    home(paths).is_some_and(|h| h.begins_chats && now() < h.seen_at + QUIET_S)
}

fn home_next(paths: &Paths, hash: &str, asker: &Asker, abort: &dyn Fn() -> bool) -> Res<Value> {
    let lock = home_lock(paths)?;
    let Some(mut home) = home(paths).filter(|h| h.secret_sha256 == hash) else { return closed() };
    home.seen_at = now();
    home.begins_chats = asker.begins();
    save_home(paths, &home)?;
    drop(lock);
    let end = Instant::now() + IDLE_WAIT;
    while !abort() {
        if home.begins_chats
            && let Some(pair) = launch_for(paths, HOME)?
        {
            return Ok(pair);
        }
        if Instant::now() >= end {
            break;
        }
        std::thread::sleep(TICK);
    }
    Ok(json!({"turn_id": null, "busy": false, "home": true}))
}

/// The line that pairs a chat. It opens one card, once.
pub fn pairing_line(code: &str) -> String {
    format!("@ntl Gọi open_relay với code {code}")
}

/// Asks the page of the app, or a card of another chat, to begin the chat this link waits for. `false`: nobody can, or
/// nobody did in time, and a window has to be opened. Only for Auto: no app can turn Think on, so a chat for Think needs
/// the user's hand anyway. `open_page` opens the page of the app when nobody is there yet, and says whether it did.
pub fn launching(paths: &Paths, link_id: &str, open_page: impl FnOnce() -> bool) -> Res<bool> {
    let Some(link) = load(paths, link_id).filter(|l| l.invite_window && l.mode == WebMode::Auto) else { return Ok(false) };
    match link.launch {
        Some((_, until)) => Ok(now() < until),
        None => {
            // An Auto chat, so that whatever the site carries over from it is Auto as well.
            let able = |l: &Link| {
                let card = l.card.as_ref().filter(|c| c.begins_chats && now() < c.seen_at + QUIET_S);
                card.is_some() && l.link_id != link_id && l.mode == WebMode::Auto && !busy(l) && !l.chat_may_be_busy()
            };
            let wait = if home_ready(paths) {
                LAUNCH_TAKE_S
            } else if open_page() {
                HOME_OPENS_S
            } else if all(paths).iter().any(able) {
                LAUNCH_TAKE_S
            } else {
                return Ok(false);
            };
            update(paths, link_id, |link| {
                link.launch = Some((Launch::Offered, now() + wait));
                Ok((true, true))
            })
        }
    }
}

/// The request for a new chat the asking page may take, if there is one. Handed out once.
fn launch_for(paths: &Paths, asking: &str) -> Res<Option<Value>> {
    let offered = |l: &Link| l.invite_window && l.launch.is_some_and(|(s, until)| s == Launch::Offered && now() < until);
    // A card's own chat is somebody's work, and beginning another one may take its place in the window.
    if asking != HOME && home_ready(paths) {
        return Ok(None);
    }
    let Some(waiting) = all(paths).into_iter().find(|l| l.link_id != asking && offered(l)) else { return Ok(None) };
    update(paths, &waiting.link_id, |link| {
        let Some(code) = link.invite().map(str::to_string).filter(|_| offered(link)) else { return Ok((false, None)) };
        link.launch = Some((Launch::Taken, now() + LAUNCH_POST_S));
        let pair = json!({"id": format!("{LAUNCH}{}", link.link_id), "text": pairing_line(&code)});
        Ok((true, Some(json!({"turn_id": null, "busy": false, "pair": pair}))))
    })
}

/// Marks what a card reports about such a request, in the place where a turn's id would be.
const LAUNCH: &str = "pair:";

fn launched(paths: &Paths, link_id: &str, outcome: Outcome) -> Res<Value> {
    update(paths, link_id, |link| {
        if !link.launch.is_some_and(|(s, _)| s == Launch::Taken) {
            return Ok((false, json!({"open": false})));
        }
        link.launch = match outcome {
            Outcome::Accepted => Some((Launch::Posted, now() + LAUNCH_POST_S)),
            // Nothing was posted: the window is next, without waiting any longer.
            Outcome::Refused => Some((Launch::Taken, 0)),
            // It may have been. The code works once, so a window beside it does no harm, but give the chat its time.
            _ => link.launch,
        };
        Ok((true, json!({"open": true})))
    })
}

/// The user knows that the chat of this session is gone: a new code, and a window for it, at once. Only for a request
/// that nobody has seen yet, so nothing can be posted twice.
pub fn pair(paths: &Paths, workspace_id: &str, session: &str) -> Res<Link> {
    match waiting(paths, workspace_id).into_iter().find(|l| l.session == session) {
        Some(link) if !link.chat_may_be_busy() => new_code(paths, &link.link_id, true).map(|_| link),
        Some(_) => err("STATE", "ChatGPT có thể vẫn đang trả lời lượt vừa hủy. Bấm Dừng trên web rồi bấm nút trong thẻ NTL"),
        None => err("STATE", "phiên này không có yêu cầu nào đang chờ thẻ. Gõ yêu cầu trước, rồi /ntl-pair trong lúc nó chờ"),
    }
}

/// Links of this project whose request waits for a card.
pub fn waiting(paths: &Paths, workspace_id: &str) -> Vec<Link> {
    let queued = |l: &Link| l.turn.as_ref().is_some_and(|t| t.open() && t.state == TurnState::Queued);
    all(paths).into_iter().filter(|l| l.workspace_id == workspace_id && queued(l)).collect()
}

/// Notes an attempt to bring the card back. `false` when the same was just tried, perhaps by another OpenCode.
pub fn recovering(paths: &Paths, link_id: &str, how: &str) -> Res<bool> {
    update(paths, link_id, |link| {
        if link.recovery().is_some_and(|(was, at)| was == how && now() < at + CARD_SILENT_S) {
            return Ok((false, false));
        }
        link.recovery = Some((how.into(), now()));
        Ok((true, true))
    })
}

/// The link of this session and mode, made on first use.
pub fn link(paths: &Paths, workspace_id: &str, session: &str, mode: WebMode) -> Res<Link> {
    let mut links = all(paths);
    if let Some(at) = links.iter().position(|l| l.workspace_id == workspace_id && l.session == session && l.mode == mode) {
        return Ok(links.swap_remove(at));
    }
    links.sort_by_key(|l| l.created_at);
    // A chat with a turn in flight, or files half way into one, is never the one to forget.
    links.retain(|l| !busy(l) && !handover_path(paths, &l.link_id).exists());
    for old in links.iter().take(links.len().saturating_sub(KEPT_LINKS - 1)) {
        let _ = fs::remove_dir_all(dir(paths, &old.link_id));
    }
    let link = Link {
        schema_version: 1,
        link_id: random_hex(8)?,
        workspace_id: workspace_id.into(),
        session: session.into(),
        mode,
        created_at: now(),
        account_epoch: evidence::epoch(paths),
        code_sha256: String::new(),
        code_at: None,
        invite: None,
        invite_window: false,
        launch: None,
        card: None,
        next_card: None,
        spare_cards: vec![],
        turn: None,
        stopping: None,
        recovery: None,
        last_answer: None,
    };
    private_dir(&dir(paths, &link.link_id))?;
    save(paths, &link)?;
    Ok(link)
}

/// The code for opening the card: the one that waits already, or a new one.
/// `window`: ntl is to open a window with the pairing line in it.
pub fn new_code(paths: &Paths, link_id: &str, window: bool) -> Res<String> {
    let secret = random_hex(12)?;
    let code = format!("{link_id}.{secret}");
    update(paths, link_id, |link| {
        // The site keeps an unsent line and shows it instead of a newer one, so an offer stays the same while it lasts.
        if let Some(code) = link.invite().map(str::to_string) {
            link.invite_window |= window;
            return Ok((true, code));
        }
        link.code_sha256 = sha256(secret.as_bytes());
        link.code_at = Some(now());
        link.invite = Some(code.clone());
        link.invite_window = window;
        link.launch = None;
        Ok((true, code))
    })
}

fn host_lock(paths: &Paths, link_id: &str) -> PathBuf {
    dir(paths, link_id).join("host.lock")
}

/// Held by the web-host that waits for this link's answer. The kernel drops it with the process, however it ends.
/// `None` while another request holds it.
pub fn hold(paths: &Paths, link_id: &str) -> Res<Option<File>> {
    let lock = open_lock(&host_lock(paths, link_id))?;
    Ok(lock.try_lock().is_ok().then_some(lock))
}

/// The open turn of a link whose OpenCode is gone. Nobody would read its answer.
pub fn orphan(paths: &Paths, link: &Link) -> Option<Turn> {
    let turn = link.turn.as_ref().filter(|t| t.state.open())?;
    let lock = OpenOptions::new().write(true).open(host_lock(paths, &link.link_id)).ok()?;
    lock.try_lock().is_ok().then(|| turn.clone())
}

/// Every open turn nobody waits for any more, in any project.
pub fn orphans(paths: &Paths) -> Vec<(Link, Turn)> {
    all(paths).into_iter().filter_map(|l| orphan(paths, &l).map(|t| (l, t))).collect()
}

/// The link a card's or a turn's token names. Says nothing about whether the token is right.
pub fn of_token(paths: &Paths, token: &str) -> Option<Link> {
    let id = token.split_once('.')?.0;
    valid_id(id).then(|| load(paths, id)).flatten()
}

/// The link whose open turn works on this task.
pub fn of_task(paths: &Paths, task_id: &str) -> Option<Link> {
    all(paths).into_iter().find(|l| l.turn.as_ref().is_some_and(|t| t.task_id == task_id && t.state.open()))
}

/// ChatGPT used the turn's task token, which only the message carries. Work that goes on also moves the deadline.
pub fn started(paths: &Paths, link: &Link) -> Res<()> {
    let later = |t: &Turn| (now() + ACTIVE_S).min(t.began_at() + TURN_MAX_S);
    let waiting = |t: &Turn| t.open() && t.state != TurnState::Queued;
    // Not for every call: each one writes the file.
    let due = |t: &Turn| waiting(t) && (t.state != TurnState::Started || t.deadline + 60 < later(t));
    let Some(id) = link.turn.as_ref().filter(|t| due(t)).map(|t| &t.id) else { return Ok(()) };
    update(paths, &link.link_id, |link| {
        let Some(turn) = link.turn.as_mut().filter(|t| t.id == *id && waiting(t)) else { return Ok((false, ())) };
        if turn.state != TurnState::Started {
            turn.enter(TurnState::Started);
        }
        turn.deadline = turn.deadline.max(later(turn));
        Ok((true, ()))
    })
}

/// ChatGPT opened one of the turn's files.
pub fn viewed(paths: &Paths, link: &Link, file: &str) -> Res<()> {
    let Some(turn_id) = link.turn.as_ref().map(|t| &t.id) else { return Ok(()) };
    update(paths, &link.link_id, |link| {
        let ours =
            |t: &&mut Turn| t.id == *turn_id && t.files.iter().any(|f| f["id"] == file) && !t.viewed.iter().any(|v| v == file);
        let new = link.turn.as_mut().filter(ours).map(|t| t.viewed.push(file.into()));
        Ok((new.is_some(), ()))
    })
}

/// Joins the turn this request already has, or tells the caller to build one.
pub fn existing(link: &Link, key: &str) -> Option<Turn> {
    let over = |t: &Turn| matches!(t.state, TurnState::Cancelled | TurnState::Expired);
    // What has ended well stays the answer to this very request, however late OpenCode asks again.
    link.turn.clone().filter(|t| t.key == key && !over(t) && (!t.state.open() || now() < t.deadline))
}

pub fn busy(link: &Link) -> bool {
    link.turn.as_ref().is_some_and(Turn::open)
}

/// Files on their way from a session's tray into a turn. Written before the first of them is copied, removed when the
/// tray has let go of them. The turn itself, once it is in the link, says that they went: one atomic write decides.
#[derive(Debug, Serialize, Deserialize)]
pub struct Handover {
    pub turn_id: String,
    pub session: String,
    account_epoch: String,
    /// Ids in the tray.
    pub items: Vec<String>,
    /// The task that was opened for the request, so that it does not stay open when the turn never came to be.
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// The process that began it is still at it.
    Pending,
    /// The turn has the files; the tray must not give them to another.
    Committed,
    /// The turn never came to be. The files are the tray's again.
    Dropped,
    /// Nothing here can tell, for example after a change of account. The files stay put until the user decides.
    Unknown,
}

fn handover_path(paths: &Paths, link_id: &str) -> PathBuf {
    dir(paths, link_id).join("handover.json")
}

pub fn hand_over(paths: &Paths, link: &Link, turn_id: &str, items: Vec<String>, task_id: Option<&str>) -> Res<()> {
    let handover = Handover {
        turn_id: turn_id.into(),
        session: link.session.clone(),
        account_epoch: link.account_epoch.clone(),
        items,
        task_id: task_id.map(str::to_string),
    };
    atomic_write(&handover_path(paths, &link.link_id), &serde_json::to_vec(&handover).expect("serializable"), 0o600)
}

pub fn handover(paths: &Paths, link_id: &str) -> Option<(Handover, Fate)> {
    let found: Handover = serde_json::from_slice(&fs::read(handover_path(paths, link_id)).ok()?).ok()?;
    let fate = match load(paths, link_id) {
        Some(link) if link.turn.as_ref().is_some_and(|t| t.id == found.turn_id) => Fate::Committed,
        link => match hold(paths, link_id) {
            Ok(Some(_)) if link.is_some() => Fate::Dropped,
            Ok(Some(_)) => Fate::Unknown,
            _ => Fate::Pending,
        },
    };
    Some((found, fate))
}

/// Every handover that is not finished, in any session.
pub fn handovers(paths: &Paths) -> Vec<(String, Handover, Fate)> {
    let entries = fs::read_dir(links_dir(paths)).into_iter().flatten().flatten();
    let one = |id: String| handover(paths, &id).map(|(h, fate)| (id, h, fate));
    entries.filter_map(|e| one(e.file_name().into_string().ok()?)).collect()
}

pub fn end_handover(paths: &Paths, link_id: &str) {
    let _ = fs::remove_file(handover_path(paths, link_id));
}

/// What a new turn is made of besides its text.
pub struct NewTurn<'a> {
    pub id: String,
    pub key: &'a str,
    pub task_id: &'a str,
    pub files: Vec<Value>,
}

/// `text` receives the token ChatGPT must return with its answer.
pub fn queue(paths: &Paths, link_id: &str, new: NewTurn, text: impl FnOnce(&str) -> String) -> Res<Turn> {
    let secret = random_hex(12)?;
    let mut turn = Turn {
        id: new.id,
        key: new.key.into(),
        state: TurnState::Queued,
        text: Some(text(&format!("{link_id}.{secret}"))),
        token_sha256: sha256(secret.as_bytes()),
        task_id: new.task_id.into(),
        deadline: now() + TURN_TTL_S,
        answer: None,
        answer_sha256: None,
        trail: vec![],
        view: None,
        card: None,
        files: new.files,
        viewed: vec![],
    };
    turn.enter(TurnState::Queued);
    let turn = update(paths, link_id, |link| {
        if busy(link) {
            return err("BUSY", "phiên này còn một lượt đang chờ ChatGPT");
        }
        if link.last_answer().is_none() {
            link.last_answer = None;
        }
        link.turn = Some(turn.clone());
        Ok((true, turn))
    })?;
    // The tray lets go of its files after this, so the name of the new file has to be on the disk first.
    crate::util::sync_dir(&dir(paths, link_id))?;
    Ok(turn)
}

/// From here on neither the card nor ChatGPT can do anything with this turn. ChatGPT itself may go on writing, so the
/// chat gets nothing new until it is known to be free.
pub fn cancel(paths: &Paths, link_id: &str, turn_id: &str) -> Res<bool> {
    end(paths, link_id, turn_id, TurnState::Cancelled)
}

/// The same for a turn whose time ran out.
pub fn expire(paths: &Paths, link_id: &str, turn_id: &str) -> Res<bool> {
    end(paths, link_id, turn_id, TurnState::Expired)
}

fn end(paths: &Paths, link_id: &str, turn_id: &str, how: TurnState) -> Res<bool> {
    update(paths, link_id, |link| {
        let Some(turn) = link.turn.as_mut().filter(|t| t.id == turn_id && t.state.open()) else {
            return Ok((false, false));
        };
        if turn.state.maybe_running() {
            link.stopping = Some(Stopping { turn_id: turn.id.clone(), token_sha256: turn.token_sha256.clone() });
        }
        turn.enter(how);
        Ok((true, true))
    })
}

/// Ends the wait for an answer that did not come although the work is done. Nothing stands in its place, and ChatGPT may
/// still hand it in as long as no other request has taken over.
pub fn reply_missing(paths: &Paths, link_id: &str, turn_id: &str) -> Res<bool> {
    update(paths, link_id, |link| {
        let running = |t: &&mut Turn| t.id == turn_id && matches!(t.state, TurnState::Sent | TurnState::Started);
        let Some(turn) = link.turn.as_mut().filter(running) else {
            return Ok((false, false));
        };
        turn.enter(TurnState::ReplyMissing);
        Ok((true, true))
    })
}

/// The answer went out on OpenCode's connection.
pub fn shown(paths: &Paths, link_id: &str, turn_id: &str) -> Res<()> {
    update(paths, link_id, |link| {
        let new = link.last_answer.as_mut().filter(|a| a.turn_id == turn_id && a.shown_at.is_none());
        Ok((new.map(|a| a.shown_at = Some(now())).is_some(), ()))
    })
}

/// What became of the last request of a task, for a report: its state, and ChatGPT's last words if there are any. Two
/// modes of one session share a task, so the later request counts.
pub fn told(paths: &Paths, task_id: &str) -> Value {
    let began = |l: &Link| l.turn.as_ref().filter(|t| t.task_id == task_id).map(|t| t.trail.first().map_or(0, |(_, at)| *at));
    let link = all(paths).into_iter().filter(|l| began(l).is_some()).max_by_key(began);
    let Some((link, turn)) = link.as_ref().and_then(|l| Some((l, l.turn.as_ref()?))) else { return Value::Null };
    let answer = link.last_answer().filter(|a| a.task_id == task_id);
    json!({"turn_id": turn.id, "state": turn.state, "mode": link.mode, "began_at": turn.began_at(), "changed_at": turn.changed_at(),
        "files": turn.files, "viewed": turn.viewed,
        // An older answer is still worth reading, but never passed off as the answer to a later request.
        "answers_this_request": answer.is_some_and(|a| a.turn_id == turn.id),
        "answer": answer.map(|a| &a.text), "answered_at": answer.map(|a| a.at), "late": answer.map(|a| a.late),
        "shown_in_opencode_at": answer.and_then(|a| a.shown_at)})
}

fn split(token: &str) -> Res<(&str, String)> {
    match token.split_once('.') {
        Some((id, secret)) if valid_id(id) => Ok((id, sha256(secret.as_bytes()))),
        _ => err("UNAUTHORIZED", "mã sai định dạng"),
    }
}

fn closed<T>() -> Res<T> {
    err("CLOSED", "thẻ này đã được thay bằng thẻ khác")
}

/// ChatGPT opened the card. Returns the secret only the card gets; an older card of this link stops working.
pub fn open(paths: &Paths, code: &str, caller: &Caller) -> Res<(Link, String)> {
    let (id, hash) = split(code)?;
    // Two cards in one chat would post the requests of two sessions into it.
    if let Some(chat) = &caller.conversation {
        let taken = |l: &Link| l.link_id != id && l.card.as_ref().is_some_and(|c| c.conversation.as_ref() == Some(chat));
        if all(paths).iter().any(|l| taken(l) && l.card_alive()) {
            return err("BUSY", "đoạn chat này đã nối với một phiên hoặc chế độ khác. Mở một đoạn chat mới cho mã này");
        }
    }
    let secret = random_hex(16)?;
    let link = update(paths, id, |link| {
        // The request it was shown for has ended by then as well.
        if link.code_sha256 != hash || link.code_at.is_some_and(|at| now() >= at + TURN_TTL_S) {
            return err("UNAUTHORIZED", "mã mở thẻ đã dùng hoặc đã cũ. Xem mã mới trong OpenCode");
        }
        link.code_sha256.clear();
        link.invite = None;
        link.invite_window = false;
        link.launch = None;
        link.next_card = None;
        link.spare_cards.clear();
        link.card = Some(Card {
            secret_sha256: sha256(secret.as_bytes()),
            mock: caller.mock,
            seen_at: now(),
            opened_at: now(),
            conversation: caller.conversation.clone(),
            subject: caller.subject.clone(),
            hidden: false,
            begins_chats: false,
        });
        // A chat that runs a new tool call has finished what it was writing.
        link.stopping = None;
        Ok((true, link.clone()))
    })?;
    Ok((link, format!("{id}.{secret}")))
}

/// What a card says about itself when it asks: which load of its page it is, and the last turn that reached it.
#[derive(Debug, Default)]
pub struct Asker {
    /// The load of its page, and `+new` behind it when its host lets an app begin a chat. Said here because a new field
    /// would have to be made known to ChatGPT by the user, in the settings of the plugin.
    pub view: Option<String>,
    pub got: Option<String>,
    pub hidden: bool,
}

impl Asker {
    fn begins(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.ends_with("+new"))
    }
    /// The page this turn was handed to says it never arrived, so it cannot have posted it.
    fn missed(&self, turn: &Turn) -> bool {
        self.view.is_some() && self.view == turn.view && self.got.as_ref() != Some(&turn.id)
    }
}

/// The card's question: is there something to post? Answers at once if so, or if a turn is under way.
pub fn next(paths: &Paths, card: &str, asker: &Asker, abort: &dyn Fn() -> bool) -> Res<Value> {
    let (id, hash) = split(card)?;
    if id == HOME {
        return home_next(paths, &hash, asker, abort);
    }
    // Every open chat gets its turn in the tunnel, however many there are.
    let open = all(paths).iter().filter(|l| l.card_alive()).count().max(1) as u32;
    let end = Instant::now() + IDLE_WAIT / open;
    let mut first = true;
    loop {
        // Look without the lock; take it only when there is something to change.
        let waiting = load(paths, id).is_some_and(|l| l.turn.is_some_and(|t| t.state == TurnState::Queued));
        if (first || waiting) && !abort() {
            first = false;
            // Held until the request is handed over, so two cards cannot both take the last free place.
            let gate = if waiting { Some(gate(paths)?) } else { None };
            let comes = gate.is_none() || place(paths, id).is_none();
            let found = update(paths, id, |link| {
                let in_charge = match link.admit(&hash) {
                    None => return closed(),
                    Some(in_charge) => in_charge,
                };
                if !in_charge {
                    // Not even noted: that would write the file for a card that has nothing to do.
                    return Ok((false, Some(json!({"turn_id": null, "busy": false, "standby": true}))));
                }
                let card = link.card.as_mut().expect("in charge");
                card.seen_at = now();
                card.hidden = asker.hidden;
                card.begins_chats = asker.begins();
                let settling = !card.mock && now() < card.opened_at + SETTLES_S;
                if let Some(old) = &link.stopping {
                    return Ok((true, Some(json!({"turn_id": null, "busy": true, "stopped": old.turn_id}))));
                }
                let Some(turn) = link.turn.as_mut().filter(|t| t.open()) else { return Ok((true, None)) };
                let found = match turn.state {
                    TurnState::Queued if settling || !comes => return Ok((true, None)),
                    TurnState::Queued => {
                        turn.enter(TurnState::Delivered);
                        turn.view = asker.view.clone();
                        turn.card = Some(hash.clone());
                        json!({"turn_id": turn.id, "text": turn.text})
                    }
                    // With another card, which may still be posting it.
                    TurnState::Delivered if turn.card.as_ref().is_some_and(|c| *c != hash) => {
                        json!({"turn_id": null, "busy": true})
                    }
                    TurnState::Delivered if asker.missed(turn) => {
                        json!({"turn_id": turn.id, "text": turn.text})
                    }
                    TurnState::NeedsClick => json!({"turn_id": turn.id, "text": turn.text, "click": true}),
                    state => {
                        // A card that had this turn would report on it before asking again, so it was loaded anew.
                        if state == TurnState::Delivered {
                            turn.enter(TurnState::DeliveryUnknown);
                        }
                        json!({"turn_id": null, "busy": true})
                    }
                };
                Ok((true, Some(found)))
            })?;
            if let Some(found) = found {
                return Ok(found);
            }
        }
        if !abort()
            && asker.begins()
            && load(paths, id).is_some_and(|l| !busy(&l) && l.mode == WebMode::Auto)
            && let Some(pair) = launch_for(paths, id)?
        {
            return Ok(pair);
        }
        if abort() || Instant::now() >= end {
            return Ok(json!({"turn_id": null, "busy": false}));
        }
        std::thread::sleep(TICK);
    }
}

fn gate(paths: &Paths) -> Res<File> {
    let path = paths.state.join("locks/turns.lock");
    let lock = open_lock(&path)?;
    lock.lock().map_err(io(path.display()))?;
    Ok(lock)
}

/// Why this link's request has to wait for others: how many are with ChatGPT, when that is as many as the user allows,
/// or when an older request is about to take the last place.
pub fn place(paths: &Paths, link_id: &str) -> Option<usize> {
    let limit = settings::load(paths).parallel as usize;
    let all = all(paths);
    let since =
        |l: &Link| l.turn.as_ref().filter(|t| t.open() && t.state == TurnState::Queued).and_then(|t| t.trail.last()).map(|t| t.1);
    let mine = all.iter().find(|l| l.link_id == link_id).and_then(since)?;
    let others = || all.iter().filter(|l| l.link_id != link_id);
    let running = others().filter(|l| l.turn.as_ref().is_some_and(|t| t.open() && t.state.maybe_running())).count();
    let older = others().filter(|l| l.card_alive() && !l.chat_may_be_busy() && since(l).is_some_and(|at| at < mine)).count();
    (running + older >= limit).then_some(running)
}

/// What the card reports about a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The host answered `ui/message` without an error.
    Accepted,
    /// The host answered with an error, so nothing was posted.
    Refused,
    /// No answer from the host in time.
    Unknown,
    /// The user pressed the button; may the card post now?
    Clicked,
    /// The user says ChatGPT stopped writing the answer to a cancelled turn.
    Stopped,
}

/// `open` tells the card whether this turn is still its business.
pub fn sent(paths: &Paths, card: &str, turn_id: &str, outcome: Outcome) -> Res<Value> {
    let (id, hash) = split(card)?;
    if let Some(waiting) = turn_id.strip_prefix(LAUNCH) {
        // Only the page of the app and a card in charge are given one.
        let known = match id {
            HOME => home(paths).is_some_and(|h| h.secret_sha256 == hash),
            _ => load(paths, id).is_some_and(|l| l.card.is_some_and(|c| c.secret_sha256 == hash)),
        };
        if !known {
            return closed();
        }
        return launched(paths, waiting, outcome);
    }
    update(paths, id, |link| {
        // Any card of this chat may speak: the one that posted could have been replaced meanwhile.
        let known = [&link.card, &link.next_card].into_iter().flatten().chain(&link.spare_cards).any(|c| c.secret_sha256 == hash);
        if !known {
            return closed();
        }
        if outcome == Outcome::Stopped {
            let ours = link.stopping.take_if(|s| s.turn_id == turn_id).is_some();
            return Ok((ours, json!({"open": ours})));
        }
        use TurnState::*;
        let Some(turn) = link.turn.as_mut().filter(|t| t.id == turn_id) else { return Ok((false, json!({"open": false}))) };
        let state = match (outcome, turn.state) {
            (Outcome::Accepted, Delivered | DeliveryUnknown) => Sent,
            (Outcome::Refused, Delivered) => NeedsClick,
            (Outcome::Unknown, Delivered) => DeliveryUnknown,
            // One click, one post: a second button for the same turn finds it delivered.
            (Outcome::Clicked, NeedsClick) => Delivered,
            // Answered or cancelled meanwhile, or ChatGPT is on it already. The card must not post it any more.
            _ => return Ok((false, json!({"open": false}))),
        };
        if outcome == Outcome::Clicked {
            turn.card = Some(hash.clone());
        }
        turn.enter(state);
        Ok((true, json!({"open": true})))
    })
}

/// Terminal control characters would act on the user's terminal when OpenCode prints them.
fn printable(text: &str) -> String {
    text.chars().filter(|c| matches!(c, '\n' | '\t') || !policy::has_hidden_chars(c.encode_utf8(&mut [0; 4]))).collect()
}

/// ChatGPT's answer. Counts once, for the turn whose token it carries, while that turn is open.
/// `close` ends the turn's task first, so OpenCode never sees an answer whose task is still open to ChatGPT. It returns
/// whether the task ended green.
///
/// `by_task` says that the caller showed the task token of this link's open turn instead: ChatGPT mixes up the two codes of
/// one message now and then.
pub fn reply(
    paths: &Paths,
    token: &str,
    by_task: bool,
    text: &str,
    caller: &Caller,
    close: impl FnOnce(&Link, &str) -> Res<bool>,
) -> Res<Value> {
    let (id, hash) = split(token)?;
    if text.trim().is_empty() || text.len() > MAX_ANSWER {
        return err("LIMIT", "câu trả lời rỗng hoặc dài hơn 256 KiB");
    }
    let answer = sha256(text.as_bytes());
    let card = random_hex(16)?;
    let late = || NtlError {
        code: "STALE", message: "người dùng đã hủy lượt này. Dừng lại, không gọi thêm tool".into()
    };
    let outcome = update(paths, id, |link| {
        // The last thing ChatGPT does with a turn is this call, so the chat is free again.
        if link.stopping.take_if(|s| s.token_sha256 == hash).is_some() {
            return Ok((true, Err(late())));
        }
        let snapshot = link.clone();
        let running = link.turn.as_ref().is_some_and(|t| t.open() && matches!(t.state, TurnState::Sent | TurnState::Started));
        let Some(turn) = link.turn.as_mut().filter(|t| t.token_sha256 == hash || by_task) else {
            // Told that the turn is over, ChatGPT gives up, and an answer lost to one wrong character stays lost.
            return if running {
                err(
                    "UNAUTHORIZED",
                    "turn_token không khớp, câu trả lời CHƯA tới người dùng. So với turn_token trong đúng tin nhắn bạn đang trả lời: \
                     nếu chép sai thì chép lại nguyên văn và gọi submit_reply lần nữa, nếu đã đúng thì lượt đó đã kết thúc, dừng lại",
                )
            } else {
                err("STALE", "lượt này đã kết thúc. Dừng lại, không gọi thêm tool")
            };
        };
        let chat = snapshot.card.as_ref().and_then(|c| c.conversation.as_ref());
        if let (Some(chat), Some(from)) = (chat, &caller.conversation)
            && chat != from
        {
            return err("UNAUTHORIZED", "lượt này thuộc một đoạn chat khác");
        }
        // The host shows this answer with a card of its own.
        let next = snapshot.card.as_ref().map(|c| Card {
            secret_sha256: sha256(card.as_bytes()),
            seen_at: 0,
            opened_at: now(),
            hidden: false,
            ..c.clone()
        });
        let accepted = |replayed: bool| json!({"accepted": true, "replayed": replayed, "mode": snapshot.mode, "card": format!("{id}.{card}")});
        match turn.state {
            TurnState::Answered if turn.answer_sha256.as_deref() == Some(&answer) => {
                link.next_card = next;
                return Ok((true, Ok((accepted(true), None))));
            }
            TurnState::Answered => return err("ID_REUSE", "lượt này đã có câu trả lời khác"),
            TurnState::Cancelled => return Err(late()),
            TurnState::Expired => return err("EXPIRED", "lượt này đã hết hạn. Dừng lại, không gọi thêm tool"),
            // The card never fetched it, so nobody can know this token.
            TurnState::Queued => return err("STATE", "lượt này chưa được gửi"),
            _ if now() >= turn.deadline => return err("EXPIRED", "lượt này đã hết hạn"),
            _ => {}
        }
        // Its task ended with the wait, and may have been opened again since for the other mode of this session.
        let late = turn.state == TurnState::ReplyMissing;
        let done = !late && close(&snapshot, &turn.task_id)?;
        turn.enter(TurnState::Answered);
        let text = policy::redact(&printable(text));
        link.last_answer = Some(Kept {
            turn_id: turn.id.clone(),
            task_id: turn.task_id.clone(),
            at: now(),
            text: text.clone(),
            late,
            shown_at: None,
        });
        turn.answer = Some(text);
        turn.answer_sha256 = Some(answer);
        link.next_card = next;
        Ok((true, Ok((accepted(false), Some((snapshot, done))))))
    })?;
    let (result, answered) = outcome?;
    if let Some((link, done)) = answered
        && let (Some(turn), Some(card)) = (link.turn, link.card)
        && !caller.mock
        && !card.mock
    {
        let round = Round {
            turn_id: turn.id,
            link_id: link.link_id,
            workspace_id: link.workspace_id,
            session: link.session,
            task_id: turn.task_id,
            card: card.secret_sha256[..12].to_string(),
            conversation: card.conversation,
            subject: caller.subject.clone().or(card.subject),
            answered_at: now(),
        };
        prove(paths, |all, epoch| {
            // The site names another user than before, whatever the user told ntl: earlier rounds say nothing now.
            let other = |p: &Proof| {
                let seen = p.last.as_ref().and_then(|r| r.subject.as_ref());
                seen.is_some() && round.subject.is_some() && seen != round.subject.as_ref()
            };
            all.retain(|_, p| !other(p));
            let proof = all.entry(link.mode).or_default();
            proof.account_epoch = epoch;
            if done {
                proof.task_done_at = Some(round.answered_at);
            }
            proof.last = Some(round);
            Ok(())
        })?;
    }
    Ok(result)
}

fn proofs(paths: &Paths) -> BTreeMap<WebMode, Proof> {
    let all: BTreeMap<WebMode, Proof> =
        fs::read(paths.state.join("web-proof.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let epoch = evidence::epoch(paths);
    all.into_iter().filter(|(_, p)| p.account_epoch == epoch).collect()
}

fn prove(paths: &Paths, change: impl FnOnce(&mut BTreeMap<WebMode, Proof>, String) -> Res<()>) -> Res<()> {
    let path = paths.state.join("locks/web-proof.lock");
    let lock = open_lock(&path)?;
    lock.lock().map_err(io(path.display()))?;
    let mut all = proofs(paths);
    change(&mut all, evidence::epoch(paths))?;
    atomic_write(&paths.state.join("web-proof.json"), &serde_json::to_vec_pretty(&all).expect("serializable"), 0o600)
}

pub fn proof(paths: &Paths, mode: WebMode) -> Proof {
    proofs(paths).remove(&mode).unwrap_or_default()
}

/// Why `/models` does not offer this mode now. `None` takes a real turn there and back, and the user's recent word that
/// this very turn ran in the right mode.
pub fn missing(paths: &Paths, mode: WebMode) -> Option<&'static str> {
    proof(paths, mode).why_not(mode, now())
}

/// The user says which mode the chat really showed for the last answered turn of `asked`.
pub fn attest(paths: &Paths, asked: WebMode, seen: WebMode) -> Res<()> {
    prove(paths, |all, _| {
        let at = now();
        let fresh = |r: &&Round| r.answered_at <= at + SKEW && at < r.answered_at + ATTEST_S;
        let round = all.get(&asked).and_then(|p| p.last.as_ref()).filter(fresh).cloned();
        let (Some(round), Some(proof)) = (round, all.get_mut(&asked)) else {
            let what = clip(asked.name(), 16);
            return err("STATE", format!("chưa có lượt {what} thật nào trong 30 phút qua. Chạy: ntl open --web --trial {what}"));
        };
        proof.confirmed = Some(Confirmed { round, seen, at });
        Ok(())
    })
}

/// For status screens. No secret and no text of a request or an answer.
pub fn describe(paths: &Paths, session: Option<&str>) -> Vec<Value> {
    let mut links = all(paths);
    links.retain(|l| session.is_none_or(|s| l.session == s));
    links.sort_by_key(|l| l.created_at);
    let turn = |t: &Turn| {
        json!({"id": t.id, "task_id": t.task_id, "state": t.state, "clicks": t.trail.windows(2).filter(|w| (w[0].0, w[1].0) == (TurnState::NeedsClick, TurnState::Delivered)).count(),
            "trail": t.trail, "answer_sha256": t.answer_sha256, "files": t.files, "viewed": t.viewed})
    };
    let one = |l: &Link| {
        json!({"mode": l.mode, "session": l.session, "workspace_id": l.workspace_id, "card": if l.card_alive() { "open" } else { "closed" }, "card_seen_at": l.seen_at(), "card_hidden": l.hidden(), "recovery": l.recovery().map(|(how, _)| how), "waits_for": place(paths, &l.link_id), "chat_saved": resume::chat_saved(paths, l),
            "mock": l.card.as_ref().map(|c| c.mock), "conversation_bound": l.card.as_ref().is_some_and(|c| c.conversation.is_some()),
            "turn": l.turn.as_ref().map(|t| t.state), "last_turn": l.turn.as_ref().map(turn),
            "answer_unseen": l.last_answer().is_some_and(|a| a.shown_at.is_none()),
            "remote": l.stopping.as_ref().map(|_| "REMOTE_CANCEL_UNKNOWN")})
    };
    links.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_page_begins_one_chat_and_only_for_a_session_that_waits() {
        let dir = std::env::temp_dir().join(format!("ntl-launch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = |name: &str| dir.join(name).join("ntl");
        let (config, state, cache, data) = (at("c"), at("s"), at("h"), at("d"));
        let paths = Paths { config, state, cache, data, opencode: dir.join("o"), home: dir.clone(), profile: "default".into() };
        paths.ensure().unwrap();
        let (caller, idle) = (Caller::default(), || false);
        let able = Asker { view: Some("a+new".into()), ..Asker::default() };
        let plain = Asker { view: Some("a".into()), ..Asker::default() };
        let wants = |session: &str, mode| {
            let link = link(&paths, "w", session, mode).unwrap();
            let code = new_code(&paths, &link.link_id, true).unwrap();
            (link.link_id, code)
        };
        // An idle chat of another session whose host lets an app begin chats.
        let (_, code) = wants("old", WebMode::Auto);
        let card = open(&paths, &code, &caller).unwrap().1;
        next(&paths, &card, &plain, &idle).unwrap();
        let (new, code) = wants("new", WebMode::Auto);
        assert!(!launching(&paths, &new, || false).unwrap(), "nobody can: a window is next");
        assert!(next(&paths, &card, &able, &idle).unwrap()["pair"].is_null(), "nobody was asked");
        assert!(launching(&paths, &new, || false).unwrap());
        let pair = next(&paths, &card, &able, &idle).unwrap()["pair"].clone();
        assert_eq!(pair["text"], pairing_line(&code));
        assert!(next(&paths, &card, &able, &idle).unwrap()["pair"].is_null(), "handed out once");
        assert!(launching(&paths, &new, || panic!("asked already")).unwrap(), "and waited for");
        assert!(sent(&paths, "ffffffffffffffff.x", pair["id"].as_str().unwrap(), Outcome::Accepted).is_err());
        sent(&paths, &card, pair["id"].as_str().unwrap(), Outcome::Refused).unwrap();
        assert!(!launching(&paths, &new, || false).unwrap(), "the host said no: the window, at once");
        assert_eq!(take_invitation(&paths, &new).unwrap(), Some(code));
        // The page of the app goes first, and an older copy of it is out.
        let (new, code) = wants("newer", WebMode::Auto);
        let old = open_home(&paths).unwrap();
        let page = open_home(&paths).unwrap();
        assert_eq!(next(&paths, &old, &able, &idle).unwrap_err().code, "CLOSED");
        next(&paths, &page, &able, &idle).unwrap();
        assert!(launching(&paths, &new, || panic!("it is there")).unwrap());
        assert!(next(&paths, &card, &able, &idle).unwrap()["pair"].is_null(), "somebody's chat keeps its window");
        let pair = next(&paths, &page, &able, &idle).unwrap()["pair"].clone();
        sent(&paths, &page, pair["id"].as_str().unwrap(), Outcome::Accepted).unwrap();
        open(&paths, &code, &caller).unwrap();
        assert!(load(&paths, &new).is_some_and(|l| l.launch.is_none() && l.has_card()));
        // No app can turn Think on.
        let (think, _) = wants("think", WebMode::Think);
        assert!(!launching(&paths, &think, || panic!("not for Think")).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_confirmation_ends_on_time_and_distrusts_the_clock() {
        let round = Round {
            turn_id: "t".into(),
            link_id: "l".into(),
            workspace_id: "w".into(),
            session: "s".into(),
            task_id: "k".into(),
            card: "c".into(),
            conversation: None,
            subject: None,
            answered_at: 1000,
        };
        let mut p = Proof { last: Some(round.clone()), ..Proof::default() };
        assert!(p.why_not(WebMode::Auto, 1001).is_some(), "nobody said anything about the mode");
        p.confirmed = Some(Confirmed { round, seen: WebMode::Auto, at: 1010 });
        assert_eq!(p.why_not(WebMode::Auto, 1010 + CONFIRMED_TTL_S - 1), None);
        assert!(p.why_not(WebMode::Auto, 1010 + CONFIRMED_TTL_S).is_some());
        assert_eq!(p.why_not(WebMode::Auto, 1010 - SKEW), None);
        assert!(p.why_not(WebMode::Auto, 1010 - SKEW - 1).unwrap().contains("đồng hồ"));
        assert!(p.why_not(WebMode::Think, 1011).unwrap().contains("chế độ khác"));
        // A later round does not make an old confirmation younger.
        p.last.as_mut().unwrap().answered_at = 1010 + CONFIRMED_TTL_S;
        assert!(p.why_not(WebMode::Auto, 1011 + CONFIRMED_TTL_S).is_some());
    }
}
