//! One OpenCode session and mode tied to one ChatGPT chat, and the single turn in flight between them.
//!
//! The chat shows an ntl card (an MCP App). The card asks for the next request, posts it with `ui/message`, and
//! ChatGPT hands its answer back by calling `submit_reply`. Two processes meet in one file: `ntl web-host` beside
//! OpenCode and `ntl mcp serve --web` behind the tunnel. A request leaves this file once and is gone from it, so no
//! crash, reload or second card can post it twice.
use crate::config::{Paths, WebMode};
use crate::evidence;
use crate::policy;
use crate::util::{Res, atomic_write, clip, err, io, now, private_dir, random_hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// tunnel-client passes one request at a time to a stdio server, so a waiting card holds up every other tool. Short
/// while idle, and no wait at all while ChatGPT works on a turn.
const IDLE_WAIT: Duration = Duration::from_millis(1500);
const TICK: Duration = Duration::from_millis(100);
/// A browser lets a hidden tab run its timers once a minute. Longer silence means the tab is gone.
const CARD_SILENT_S: u64 = 90;
pub const TURN_TTL_S: u64 = 1500;
const MAX_ANSWER: usize = 256 * 1024;
const KEPT_LINKS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TurnState {
    /// Waiting for the card.
    Queued,
    /// Handed to the card. Whether ChatGPT got it is unknown until the card says so.
    Delivered,
    /// ChatGPT accepted the message.
    Sent,
    /// ChatGPT refused an automatic message; the card shows a button for the user.
    NeedsClick,
    Answered,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    /// Identifies the request, so OpenCode repeating it after a dropped connection joins the same turn.
    key: String,
    pub state: TurnState,
    /// Taken out when the card fetches it.
    text: Option<String>,
    token_sha256: String,
    pub task_id: String,
    pub deadline: u64,
    pub answer: Option<String>,
    answer_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Card {
    secret_sha256: String,
    mock: bool,
    seen_at: u64,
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
    /// Opens a card in a chat. Replaced each time it is shown to the user.
    code_sha256: String,
    card: Option<Card>,
    pub turn: Option<Turn>,
}

impl Link {
    pub fn card_alive(&self) -> bool {
        self.card.as_ref().is_some_and(|c| now() < c.seen_at + CARD_SILENT_S)
    }
}

/// What has really happened with one mode on this account.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Proof {
    account_epoch: String,
    /// The last turn that came from OpenCode and whose answer ChatGPT returned.
    pub answered_at: Option<u64>,
    /// The mode the user saw for that turn.
    pub seen: Option<WebMode>,
    pub seen_at: Option<u64>,
    /// A task whose patch and green test came through the same way.
    pub task_done_at: Option<u64>,
}

fn links_dir(paths: &Paths) -> PathBuf {
    paths.state.join("relay")
}

fn dir(paths: &Paths, id: &str) -> PathBuf {
    links_dir(paths).join(id)
}

fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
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
    let lock = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    lock.lock().map_err(io(path.display()))?;
    let Some(mut link) = load(paths, id) else { return gone() };
    let (changed, out) = change(&mut link)?;
    if changed {
        save(paths, &link)?;
    }
    Ok(out)
}

fn all(paths: &Paths) -> Vec<Link> {
    let entries = fs::read_dir(links_dir(paths)).into_iter().flatten().flatten();
    entries.filter_map(|e| load(paths, e.file_name().to_str()?)).collect()
}

/// Whether ChatGPT may reach this workspace through a server that serves every relay.
pub fn serves(paths: &Paths, workspace_id: &str) -> bool {
    all(paths).iter().any(|l| l.workspace_id == workspace_id)
}

/// The link of this session and mode, made on first use.
pub fn link(paths: &Paths, workspace_id: &str, session: &str, mode: WebMode) -> Res<Link> {
    let mut links = all(paths);
    if let Some(at) = links.iter().position(|l| l.workspace_id == workspace_id && l.session == session && l.mode == mode) {
        return Ok(links.swap_remove(at));
    }
    links.sort_by_key(|l| l.created_at);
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
        card: None,
        turn: None,
    };
    private_dir(&dir(paths, &link.link_id))?;
    save(paths, &link)?;
    Ok(link)
}

/// A fresh code for opening the card. The previous one stops working.
pub fn new_code(paths: &Paths, link_id: &str) -> Res<String> {
    let secret = random_hex(12)?;
    update(paths, link_id, |link| {
        link.code_sha256 = sha256(secret.as_bytes());
        Ok((true, ()))
    })?;
    Ok(format!("{link_id}.{secret}"))
}

/// Joins the turn this request already has, or tells the caller to build one.
pub fn existing(link: &Link, key: &str) -> Option<Turn> {
    link.turn.clone().filter(|t| t.key == key && t.state != TurnState::Cancelled && now() < t.deadline)
}

pub fn busy(link: &Link) -> bool {
    link.turn.as_ref().is_some_and(|t| !matches!(t.state, TurnState::Answered | TurnState::Cancelled) && now() < t.deadline)
}

/// `text` receives the token ChatGPT must return with its answer.
pub fn queue(paths: &Paths, link_id: &str, key: &str, task_id: &str, text: impl FnOnce(&str) -> String) -> Res<Turn> {
    let secret = random_hex(12)?;
    let turn = Turn {
        id: random_hex(6)?,
        key: key.into(),
        state: TurnState::Queued,
        text: Some(text(&format!("{link_id}.{secret}"))),
        token_sha256: sha256(secret.as_bytes()),
        task_id: task_id.into(),
        deadline: now() + TURN_TTL_S,
        answer: None,
        answer_sha256: None,
    };
    update(paths, link_id, |link| {
        if busy(link) {
            return err("BUSY", "phiên này còn một lượt đang chờ ChatGPT");
        }
        link.turn = Some(turn.clone());
        Ok((true, turn))
    })
}

/// From here on neither the card nor ChatGPT can do anything with this turn.
pub fn cancel(paths: &Paths, link_id: &str, turn_id: &str) -> Res<bool> {
    update(paths, link_id, |link| {
        let Some(turn) = link.turn.as_mut().filter(|t| t.id == turn_id && t.state != TurnState::Answered) else {
            return Ok((false, false));
        };
        turn.state = TurnState::Cancelled;
        turn.text = None;
        Ok((true, true))
    })
}

fn split(token: &str) -> Res<(&str, String)> {
    match token.split_once('.') {
        Some((id, secret)) if valid_id(id) => Ok((id, sha256(secret.as_bytes()))),
        _ => err("UNAUTHORIZED", "mã sai định dạng"),
    }
}

/// ChatGPT opened the card. Returns the secret only the card gets; an older card of this link stops working.
pub fn open(paths: &Paths, code: &str, mock: bool) -> Res<(Link, String)> {
    let (id, hash) = split(code)?;
    let secret = random_hex(16)?;
    let link = update(paths, id, |link| {
        if link.code_sha256 != hash {
            return err("UNAUTHORIZED", "mã mở thẻ đã cũ. Xem mã mới trong OpenCode");
        }
        link.card = Some(Card { secret_sha256: sha256(secret.as_bytes()), mock, seen_at: now() });
        Ok((true, link.clone()))
    })?;
    Ok((link, format!("{id}.{secret}")))
}

/// The card's question: is there something to post? Answers at once if so, or if a turn is under way.
pub fn next(paths: &Paths, card: &str, abort: &dyn Fn() -> bool) -> Res<Value> {
    let (id, hash) = split(card)?;
    let end = Instant::now() + IDLE_WAIT;
    let mut first = true;
    loop {
        // Look without the lock; take it only when there is something to change.
        let waiting = load(paths, id).is_some_and(|l| l.turn.is_some_and(|t| t.state == TurnState::Queued));
        if (first || waiting) && !abort() {
            first = false;
            let found = update(paths, id, |link| {
                let Some(card) = link.card.as_mut().filter(|c| c.secret_sha256 == hash) else {
                    return err("CLOSED", "thẻ này đã được thay bằng thẻ khác");
                };
                card.seen_at = now();
                let turn = link.turn.as_mut().filter(|t| t.state == TurnState::Queued && now() < t.deadline);
                let found = turn.and_then(|t| {
                    t.state = TurnState::Delivered;
                    Some(json!({"turn_id": t.id, "text": t.text.take()?}))
                });
                Ok((true, found.or_else(|| busy(link).then(|| json!({"turn_id": null, "busy": true})))))
            })?;
            if let Some(found) = found {
                return Ok(found);
            }
        }
        if abort() || Instant::now() >= end {
            return Ok(json!({"turn_id": null, "busy": false}));
        }
        std::thread::sleep(TICK);
    }
}

/// What the host said when the card posted the message.
pub fn sent(paths: &Paths, card: &str, turn_id: &str, accepted: bool) -> Res<Value> {
    let (id, hash) = split(card)?;
    update(paths, id, |link| {
        if link.card.as_ref().is_none_or(|c| c.secret_sha256 != hash) {
            return err("CLOSED", "thẻ này đã được thay bằng thẻ khác");
        }
        let turn = link.turn.as_mut().filter(|t| t.id == turn_id);
        let Some(turn) = turn.filter(|t| matches!(t.state, TurnState::Delivered | TurnState::NeedsClick)) else {
            // Answered before the host confirmed, or cancelled meanwhile. The card must not post it any more.
            return Ok((false, json!({"open": false})));
        };
        turn.state = if accepted { TurnState::Sent } else { TurnState::NeedsClick };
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
pub fn reply(paths: &Paths, token: &str, text: &str, mock: bool, close: impl FnOnce(&Link, &str) -> Res<bool>) -> Res<Value> {
    let (id, hash) = split(token)?;
    if text.trim().is_empty() || text.len() > MAX_ANSWER {
        return err("LIMIT", "câu trả lời rỗng hoặc dài hơn 256 KiB");
    }
    let answer = sha256(text.as_bytes());
    let (result, link) = update(paths, id, |link| {
        let snapshot = link.clone();
        let Some(turn) = link.turn.as_mut().filter(|t| t.token_sha256 == hash) else {
            return err("STALE", "lượt này đã kết thúc. Dừng lại, không gọi thêm tool");
        };
        match turn.state {
            TurnState::Answered if turn.answer_sha256.as_deref() == Some(&answer) => {
                return Ok((false, (json!({"accepted": true, "replayed": true}), None)));
            }
            TurnState::Answered => return err("ID_REUSE", "lượt này đã có câu trả lời khác"),
            TurnState::Cancelled => return err("STALE", "người dùng đã hủy lượt này. Dừng lại, không gọi thêm tool"),
            // The card never fetched it, so nobody can know this token.
            TurnState::Queued => return err("STATE", "lượt này chưa được gửi"),
            _ if now() >= turn.deadline => return err("EXPIRED", "lượt này đã hết hạn"),
            _ => {}
        }
        let done = close(&snapshot, &turn.task_id)?;
        turn.state = TurnState::Answered;
        turn.answer = Some(policy::redact(&printable(text)));
        turn.answer_sha256 = Some(answer);
        Ok((true, (json!({"accepted": true, "replayed": false}), Some((snapshot, done)))))
    })?;
    if let Some((link, done)) = &link
        && !mock
        && link.card.as_ref().is_some_and(|c| !c.mock)
    {
        prove(paths, link.mode, |p| {
            p.answered_at = Some(now());
            if *done {
                p.task_done_at = p.answered_at;
            }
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

fn prove(paths: &Paths, mode: WebMode, change: impl FnOnce(&mut Proof)) -> Res<()> {
    let mut all = proofs(paths);
    let proof = all.entry(mode).or_default();
    proof.account_epoch = evidence::epoch(paths);
    change(proof);
    atomic_write(&paths.state.join("web-proof.json"), &serde_json::to_vec_pretty(&all).expect("serializable"), 0o600)
}

pub fn proof(paths: &Paths, mode: WebMode) -> Proof {
    proofs(paths).remove(&mode).unwrap_or_default()
}

/// Real turns there and back, and the user saw the right mode. Nothing less puts a model in `/models`.
pub fn verified(paths: &Paths, mode: WebMode) -> bool {
    let p = proof(paths, mode);
    p.answered_at.is_some() && p.seen == Some(mode)
}

/// The user says which mode the chat really showed for the last answered turn of `asked`.
pub fn attest(paths: &Paths, asked: WebMode, seen: WebMode) -> Res<()> {
    if proof(paths, asked).answered_at.is_none_or(|at| now() > at + 1800) {
        let what = clip(asked.name(), 16);
        return err("STATE", format!("chưa có lượt {what} thật nào trong 30 phút qua. Chạy: ntl open --web --trial {what}"));
    }
    prove(paths, asked, |p| (p.seen, p.seen_at) = (Some(seen), Some(now())))
}

/// For status screens. No secret and no text of a request or an answer.
pub fn describe(paths: &Paths, session: &str) -> Vec<Value> {
    all(paths)
        .iter()
        .filter(|l| l.session == session)
        .map(|l| json!({"mode": l.mode, "card": if l.card_alive() { "open" } else { "closed" }, "turn": l.turn.as_ref().map(|t| t.state)}))
        .collect()
}
