//! One OpenCode session and mode tied to one ChatGPT chat, and the single turn in flight between them.
//!
//! The chat shows an ntl card (an MCP App). The card asks for the next request, posts it with `ui/message`, and
//! ChatGPT hands its answer back by calling `submit_reply`. Two processes meet in one file: `ntl web-host` beside
//! OpenCode and `ntl mcp serve --web` behind the tunnel. A card gets a request once. Only a request the chat refused is
//! handed out again, and then only for the user's own click, so no crash, reload or second card can post it twice.
use crate::browser;
use crate::config::{Paths, Project, WebMode};
use crate::evidence;
use crate::policy;
use crate::resume;
use crate::session::Store;
use crate::settings;
use crate::util::{NtlError, Res, atomic_write, clip, err, io, now, now_ms, private_dir, random_hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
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
const QUIET_S: u64 = 20;
/// A card waits two minutes for the host to take a message and then says what came of it. One that is silent for longer
/// went away with the request in its hands.
const POSTS_S: u64 = 130;
const SPARE_CARDS: usize = 8;
/// How long a chat counts as busy with a request that was called off, when nobody says otherwise. After that the next one
/// is offered to it: a chat that still writes refuses it, and nothing is posted.
const STOPPING_S: u64 = 300;
/// From asking for a window until the browser behind it runs.
const STARTS_S: u64 = 20;
/// How long the card of another chat has to take a request that waits for a chat of its own, and how long ago it may have
/// been heard. After a tunnel was replaced, cards took up to 18 seconds to ask again. Then the user is asked to pair one.
const CARRY_S: u64 = 40;
const PAIR_TTL_S: u64 = 180;
pub const TURN_TTL_S: u64 = 1500;
/// ChatGPT calling tools for a turn is progress, and keeps it open this much longer, up to `TURN_MAX_S` in all.
const ACTIVE_S: u64 = 900;
/// No longer than a task token lives.
const TURN_MAX_S: u64 = 3600;
/// How long an answer stays on this machine to be read again or built on.
const KEPT_ANSWER_S: u64 = 7 * 24 * 3600;
const MAX_ANSWER: usize = 256 * 1024;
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
    /// No supported way to prove Think for this outgoing message. Only a local simulated host may advance it.
    WaitingForThink,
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
    /// The nearest state that 0.6.0 knows.
    fn plain(self) -> Self {
        match self {
            Self::ReplyMissing => Self::Answered,
            Self::Expired => Self::Cancelled,
            known => known,
        }
    }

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message_sha256: Option<String>,
    #[serde(serialize_with = "plain_state")]
    pub state: TurnState,
    /// The state, when it is one that ntl 0.6.0 cannot read. It would take the whole link for lost after a rollback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<TurnState>,
    /// Dropped as soon as the chat took it or nobody can tell.
    text: Option<String>,
    token_sha256: String,
    pub task_id: String,
    pub deadline: u64,
    pub answer: Option<String>,
    answer_sha256: Option<String>,
    /// Each state and when it began, in milliseconds.
    #[serde(default)]
    #[serde(serialize_with = "plain_trail")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dispatch: Option<Dispatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    confirm_sha256: Option<String>,
    /// OpenCode went away before the answer came. The work ends as if it was called off; the words are still the user's.
    #[serde(default)]
    pub left: bool,
    /// The card of another chat posted it into a new one.
    #[serde(default)]
    pub carried: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Dispatch {
    at: u64,
    generation: u64,
    simulated: bool,
    attempt: u32,
    #[serde(default)]
    receipt: Option<Outcome>,
    #[serde(default)]
    via_mcp: bool,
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

fn plain_state<S: serde::Serializer>(state: &TurnState, to: S) -> Result<S::Ok, S::Error> {
    state.plain().serialize(to)
}

fn plain_trail<S: serde::Serializer>(trail: &[(TurnState, u64)], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(trail.iter().map(|(state, at)| (state.plain(), at)))
}

impl Turn {
    fn open(&self) -> bool {
        self.state.open() && now() < self.deadline
    }

    /// A card had it when its OpenCode died, so ChatGPT may have it, and may still hand in the answer.
    pub fn left_there(&self) -> bool {
        self.left && self.state == TurnState::Cancelled && self.trail.iter().any(|(state, _)| state.maybe_running())
    }

    pub fn may_still_come(&self) -> bool {
        self.left_there() && now() < self.changed_at() + STOPPING_S
    }

    /// No card has had it yet, not even one that could not post it.
    pub fn untouched(&self) -> bool {
        self.trail.len() == 1
    }

    fn pairable(&self) -> bool {
        matches!(self.state, TurnState::Queued | TurnState::WaitingForThink)
    }

    fn receipt_id(&self) -> String {
        match self.dispatch.as_ref().map(|d| d.attempt).unwrap_or(1) {
            0 | 1 => self.id.clone(),
            number => format!("{}/{number}", self.id),
        }
    }

    fn claim(&mut self, view: Option<String>, card: String, generation: u64, simulated: bool) {
        let attempt = self.dispatch.as_ref().map_or(1, |d| d.attempt.saturating_add(1));
        self.confirm_sha256 = None;
        self.dispatch = Some(Dispatch { at: now_ms(), generation, simulated, attempt, receipt: None, via_mcp: false });
        self.view = view;
        self.card = Some(card);
        self.enter(TurnState::Delivered);
    }

    pub(crate) fn via_mcp(&self) -> bool {
        self.dispatch.as_ref().is_some_and(|d| d.via_mcp)
    }

    fn offer(&self, mode: WebMode, click: bool) -> Value {
        json!({"turn_id": self.id, "receipt_id": self.receipt_id(), "text": self.text, "click": click,
            "requested_mode": mode, "mode_source": if self.dispatch.as_ref().is_some_and(|d| d.simulated) {
                "SIMULATED_HOST"
            } else { "UNKNOWN" }})
    }

    /// When it entered its present state, in seconds.
    pub fn changed_at(&self) -> u64 {
        self.trail.last().map_or(0, |(_, at)| at / 1000)
    }

    fn began_at(&self) -> u64 {
        self.trail.first().map_or(0, |(_, at)| at / 1000)
    }

    /// From the user's request to its present state. The same however often OpenCode comes back for the answer.
    pub fn took(&self) -> u64 {
        self.changed_at().saturating_sub(self.began_at())
    }

    /// How often the chat was seen to take its message.
    pub fn times_sent(&self) -> usize {
        self.trail.iter().filter(|(state, _)| *state == TurnState::Sent).count()
    }

    fn enter(&mut self, state: TurnState) {
        self.state = state;
        self.ended = (state != state.plain()).then_some(state);
        self.trail.push((state, now_ms()));
        if !matches!(state, TurnState::Queued | TurnState::WaitingForThink | TurnState::Delivered | TurnState::NeedsClick) {
            self.text = None;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Card {
    secret_sha256: String,
    mock: bool,
    #[serde(default, deserialize_with = "seen_timestamp")]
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
    /// The load of its page that asked last, and when that load was first heard.
    #[serde(default)]
    view: Option<String>,
    #[serde(default)]
    loaded_at: u64,
}

fn seen_timestamp<'de, D: serde::Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
    Ok(Value::deserialize(from)?.as_u64().unwrap_or(0))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pairing {
    turn_id: String,
    sender: String,
    #[serde(default)]
    mock: Option<bool>,
    conversation: String,
    subject: String,
    outcome: Option<Outcome>,
}

/// A turn cancelled here while ChatGPT may still be writing. Nobody can stop ChatGPT from outside.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Stopping {
    turn_id: String,
    token_sha256: String,
    #[serde(default)]
    at: u64,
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
    /// Until when the card of another chat may take the waiting request into a new chat.
    #[serde(default)]
    carry_until: Option<u64>,
    #[serde(default)]
    generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pairing: Option<Pairing>,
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
    /// A card began this chat, so nobody looked at its mode when it was made.
    #[serde(default)]
    begun_by_card: bool,
}

/// Dispatch observations never inherit a profile-level or previous-turn confirmation.
fn mode_facts(paths: &Paths, link: &Link, turn: &Turn) -> Value {
    let proof = proof(paths, link.mode);
    let historical = proof.confirmed.as_ref().filter(|c| c.round.link_id == link.link_id && c.round.turn_id == turn.id);
    let dispatch = turn.dispatch.as_ref();
    let simulated = dispatch.is_some_and(|d| d.simulated);
    json!({
        "requested_mode": link.mode, "route_mode": link.mode, "turn_id": turn.id,
        "profile_alias": profile_alias(link), "link_generation": dispatch.map_or(link.generation, |d| d.generation),
        "mode_source": if simulated { "SIMULATED_HOST" } else { "UNKNOWN" },
        "observed_mode": simulated.then_some(link.mode), "backend_identity": null,
        "observation_time": dispatch.map(|d| d.at / 1000),
        "state_at_dispatch": dispatch.map(|_| if simulated { "SIMULATED_FOR_TURN" } else { "AUTO_DEFAULT_REQUESTED" }),
        "send_path": dispatch.map(|d| if d.via_mcp { "MCP_PAIR_CONFIRM" } else { "UI_MESSAGE_ACTIVE" }),
        "delivery_state": turn.state, "send_receipt": dispatch.and_then(|d| d.receipt),
        "offered_at": turn.began_at(), "confirmed_at": historical.map(|c| c.at),
        "expires_at": historical.map(|c| c.at.saturating_add(CONFIRMED_TTL_S)),
        "user_observation": historical.map(|c| json!({
            "mode_source": if c.seen == link.mode { "USER_CONFIRMED_FOR_TURN" } else { "MISMATCH" },
            "observed_mode": c.seen, "observation_time": c.at
        })),
    })
}

fn profile_alias(link: &Link) -> String {
    format!("ntl-{}", &sha256(link.account_epoch.as_bytes())[..12])
}

impl Link {
    pub(crate) fn check_destination(&self, caller: &Caller) -> Res<()> {
        if self.turn.as_ref().is_some_and(Turn::via_mcp)
            && !self.card.as_ref().is_some_and(|c| {
                c.mock == caller.mock
                    && c.conversation.is_some()
                    && c.conversation == caller.conversation
                    && c.subject.is_some()
                    && c.subject == caller.subject
            })
        {
            return err("UNAUTHORIZED", "chỉ đoạn chat đích đã xác nhận mới được dùng lượt này");
        }
        Ok(())
    }

    fn known_card(&self, hash: &str, caller: &Caller) -> bool {
        [&self.card, &self.next_card].into_iter().flatten().chain(&self.spare_cards).any(|c| {
            c.secret_sha256 == hash
                && c.mock == caller.mock
                && c.conversation.as_ref().zip(caller.conversation.as_ref()).is_none_or(|(a, b)| a == b)
                && c.subject.as_ref().zip(caller.subject.as_ref()).is_none_or(|(a, b)| a == b)
        })
    }

    /// ChatGPT's last answer in this chat, while it is kept.
    pub fn last_answer(&self) -> Option<&Kept> {
        self.last_answer.as_ref().filter(|a| now() < a.at + KEPT_ANSWER_S)
    }
    pub fn card_alive(&self) -> bool {
        self.seen_at().is_some_and(|at| now().checked_sub(at).is_some_and(|age| age < CARD_SILENT_S))
    }

    /// A real chat has had this link's card. It may be closed now.
    pub fn paired(&self) -> bool {
        self.card.as_ref().is_some_and(|c| !c.mock)
    }

    /// A pairing already consumed its invitation. Do not offer a second one while the widget loads.
    pub fn has_card(&self) -> bool {
        self.card.as_ref().is_some_and(|c| c.seen_at > 0)
    }

    // open_relay is a model tool, not a heartbeat from the app. Earlier builds
    // initialized both timestamps to the pairing time, before the first relay_next.
    pub fn awaiting_widget(&self) -> bool {
        self.card.as_ref().is_some_and(|c| c.opened_at != 0 && c.loaded_at == 0 && c.seen_at == c.opened_at)
    }

    pub fn seen_at(&self) -> Option<u64> {
        self.card.as_ref().map(|c| c.seen_at).filter(|&at| at != 0 && at <= now() && !self.awaiting_widget())
    }

    pub fn conversation(&self) -> Option<&str> {
        self.card.as_ref().and_then(|c| c.conversation.as_deref())
    }

    pub fn code_used(&self) -> bool {
        self.code_sha256.is_empty()
    }

    /// The code nobody has used yet, unless it is too old.
    pub fn invite(&self) -> Option<&str> {
        self.invite.as_deref().filter(|_| self.code_at.is_some_and(fresh_code))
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
        let waits = self.turn.as_ref().filter(|t| t.open() && t.pairable()).and_then(|t| t.trail.last());
        let unheard = |at: u64| now() >= at + resume::GRACE_S && self.seen_at().is_some_and(|seen| seen < at);
        self.has_card() && !self.chat_may_be_busy() && (!self.card_alive() || waits.is_some_and(|(_, ms)| unheard(ms / 1000)))
    }

    pub fn chat_may_be_busy(&self) -> bool {
        self.stopping.as_ref().is_some_and(|s| now() < s.at + STOPPING_S)
    }

    /// Since when nothing has been heard from the card that took the request. Another card of the chat says nothing about
    /// it, nor does one that carries the request into a chat of its own.
    pub fn taker_heard(&self) -> Option<u64> {
        let turn = self.turn.as_ref()?;
        let in_charge = self.card.as_ref().filter(|c| !turn.carried && turn.card.as_ref() == Some(&c.secret_sha256));
        Some(in_charge.map_or(turn.changed_at(), |c| c.seen_at))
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
        (now >= c.at.saturating_add(CONFIRMED_TTL_S)).then_some("lời xác nhận chế độ đã quá 7 ngày")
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
    let mut link: Link = serde_json::from_slice(&fs::read(dir(paths, id).join("link.json")).ok()?).ok()?;
    if let Some(turn) = &mut link.turn
        && let Some(ended) = turn.ended
    {
        turn.state = ended;
        if let Some(last) = turn.trail.last_mut() {
            last.0 = ended;
        }
    }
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
    let simulated = cfg!(debug_assertions) && std::env::var_os("NTL_TEST_RESUME_MOCK").is_some() && simulated_host(true);
    links.retain(|l| {
        l.workspace_id == workspace_id && l.mode == mode && l.card.as_ref().is_some_and(|card| card.mock == simulated)
    });
    links.sort_by_key(|l| std::cmp::Reverse(l.seen_at()));
    links
}

/// The paired link of this session that was heard last.
pub fn latest(paths: &Paths, workspace_id: &str, session: &str) -> Option<Link> {
    let mine = |mode| paired(paths, workspace_id, mode).into_iter().find(|l| l.session == session);
    WebMode::ALL.into_iter().filter_map(mine).max_by_key(Link::seen_at)
}

/// Whether any project has a request under way that somebody still waits for. One whose OpenCode was killed holds up
/// nothing, least of all the change to a new version.
pub fn any_busy(paths: &Paths) -> bool {
    all(paths).iter().any(|l| busy(l) && orphan(paths, l).is_none())
}

/// The code of a link that wants a window, for the one process that is to open it.
pub fn take_invitation(paths: &Paths, link_id: &str) -> Res<Option<String>> {
    if !load(paths, link_id).is_some_and(|l| l.invite_window) {
        return Ok(None);
    }
    update(paths, link_id, |link| {
        let wanted = std::mem::take(&mut link.invite_window);
        Ok((wanted, link.invite().filter(|_| wanted).map(str::to_string)))
    })
}

/// The line that pairs a chat. It opens one card, once.
pub fn pairing_line(code: &str) -> String {
    format!("@ntl Gọi open_relay với code {code}")
}

/// Marks a request that a card took into a new chat, in the place where a turn's id would be.
const CARRIED: &str = "pair:";

fn can_begin_chat(c: &Card) -> bool {
    c.begins_chats && c.conversation.is_some() && c.subject.is_some()
}

/// An idle, identified conversation whose host lets its card request a separate conversation.
fn may_carry(link: &Link, browser: Option<u64>) -> bool {
    // The last questions of a page that was closed can sit in the tunnel and arrive when the next browser runs already. Only
    // a page that was loaded in this browser is there to post anything.
    let here = |c: &Card| browser.is_none_or(|since| c.loaded_at >= since);
    let card = link
        .card
        .as_ref()
        .is_some_and(|c| can_begin_chat(c) && now().checked_sub(c.seen_at).is_some_and(|age| age < CARRY_S) && here(c));
    card && !busy(link) && !link.chat_may_be_busy()
}

/// Chats of last time whose card, once open again, could carry a request of this link. Last heard first.
pub fn carriers(paths: &Paths, link_id: &str) -> Vec<Link> {
    let able = |l: &Link| l.link_id != link_id && l.card.as_ref().is_some_and(can_begin_chat);
    let mut links = all(paths);
    links.retain(able);
    links.sort_by_key(|l| std::cmp::Reverse(l.seen_at()));
    links
}

pub fn could_carry(paths: &Paths, link_id: &str) -> bool {
    !carriers(paths, link_id).is_empty()
}

/// The task of the request this session made last, whichever mode it went to.
pub fn last_task(paths: &Paths, session: &str) -> Option<String> {
    let turns = all(paths).into_iter().filter(|l| l.session == session).filter_map(|l| l.turn);
    turns.max_by_key(|t| t.trail.first().map(|(_, at)| *at)).map(|t| t.task_id)
}

/// Whether a request of this link could go into a new chat right now without the user.
pub fn can_carry(paths: &Paths, link_id: &str) -> bool {
    let browser = browser::since(paths);
    all(paths).iter().any(|l| l.link_id != link_id && may_carry(l, browser))
}

/// The same as `carry`, for cards heard at `since` or later: the others went with a browser that was closed.
pub fn carry_since(paths: &Paths, link_id: &str, since: u64) -> Res<bool> {
    let browser = browser::since(paths);
    let back = |l: &Link| l.link_id != link_id && may_carry(l, browser) && l.seen_at().is_some_and(|at| at >= since);
    if all(paths).iter().any(back) { carry(paths, link_id) } else { Ok(false) }
}

/// Offers only a control message to an identified card, never the destination's request or task token.
pub fn carry(paths: &Paths, link_id: &str) -> Res<bool> {
    if !can_carry(paths, link_id) {
        return Ok(false);
    }
    update(paths, link_id, |link| {
        let fits = !link.has_card()
            && link.pairing.is_none()
            && link.invite().is_none()
            && link.turn.as_ref().is_some_and(|t| t.open() && t.pairable());
        if fits {
            link.carry_until = Some(now() + CARRY_S);
        }
        Ok((fits, fits))
    })
}

impl Link {
    pub fn pairing_uncertain(&self) -> bool {
        self.pairing.as_ref().is_some_and(|p| p.outcome == Some(Outcome::Unknown))
    }

    /// Offered to the cards of other chats right now.
    pub fn offered(&self) -> bool {
        self.carry_until.is_some_and(|until| now() < until) || (self.pairing.is_some() && self.code_at.is_some_and(fresh_code))
    }
}

fn carried_by(paths: &Paths, asking: &str, card: &str) -> Res<Option<Value>> {
    let _gate = gate(paths)?;
    let browser = browser::since(paths);
    let Some(source) = load(paths, asking).filter(|l| may_carry(l, browser)) else { return Ok(None) };
    let Some((conversation, subject, mock)) = source
        .card
        .as_ref()
        .filter(|c| c.secret_sha256 == card)
        .and_then(|c| Some((c.conversation.as_ref()?, c.subject.as_ref()?, c.mock)))
    else {
        return Ok(None);
    };
    let waits = |l: &Link| {
        !l.has_card()
            && l.pairing.is_none()
            && l.invite().is_none()
            && l.carry_until.is_some_and(|until| now() < until)
            && l.turn.as_ref().is_some_and(|t| t.open() && t.pairable())
    };
    let fits = |l: &Link| {
        l.link_id != asking
            && waits(l)
            && l.card.as_ref().is_none_or(|old| old.subject.as_ref() == Some(subject) && old.mock == mock)
            && orphan(paths, l).is_none()
    };
    let links = all(paths);
    let Some(waiting) = links.iter().filter(|l| fits(l)).min_by_key(|l| l.turn.as_ref().map(Turn::began_at)) else {
        return Ok(None);
    };
    // Prefer a visible chat for target:new. Give it two polling cycles, not the
    // whole invitation lifetime: a recently visible page may already be gone.
    if source.hidden()
        && waiting.carry_until.is_some_and(|end| end.saturating_sub(now()) > CARRY_S - 5)
        && links.iter().any(|l| l.link_id != asking && !l.hidden() && may_carry(l, browser))
    {
        return Ok(None);
    }
    update(paths, &waiting.link_id, |link| {
        if !waits(link) {
            return Ok((false, None));
        }
        let turn_id = link.turn.as_ref().expect("it waits").id.clone();
        link.invite = None;
        let secret = random_hex(12)?;
        let code = format!("{}.{secret}", link.link_id);
        link.code_sha256 = sha256(secret.as_bytes());
        link.code_at = Some(now());
        link.carry_until = None;
        link.pairing = Some(Pairing {
            turn_id: turn_id.clone(),
            sender: card.into(),
            mock: Some(mock),
            conversation: conversation.clone(),
            subject: subject.clone(),
            outcome: None,
        });
        let pair = json!({"id": format!("{CARRIED}{}.{turn_id}", link.link_id), "text": pairing_line(&code)});
        Ok((true, Some(json!({"turn_id": null, "busy": false, "pair": pair}))))
    })
}

/// What the host did with it. Only the card that took it may say so.
fn carried_sent(paths: &Paths, name: &str, card: &str, outcome: Outcome) -> Res<Value> {
    let Some((link_id, turn_id)) = name.split_once('.') else { return closed() };
    update(paths, link_id, |link| {
        let Some(pair) = link.pairing.as_mut().filter(|p| p.turn_id == turn_id && p.sender == card) else {
            return Ok((false, json!({"open": false})));
        };
        if !matches!(outcome, Outcome::Accepted | Outcome::Refused | Outcome::Unknown) {
            return err("STATE", "biên nhận ghép không hợp lệ");
        }
        if let Some(previous) = pair.outcome {
            return Ok((false, json!({"open": previous == outcome})));
        }
        pair.outcome = Some(outcome);
        if outcome == Outcome::Refused {
            link.code_sha256.clear();
            link.code_at = None;
        }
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
    let queued = |l: &Link| l.turn.as_ref().is_some_and(|t| t.open() && t.pairable());
    all(paths).into_iter().filter(|l| l.workspace_id == workspace_id && queued(l)).collect()
}

/// Notes an attempt to bring the card back. `false` when the same was just tried, perhaps by another OpenCode. What was
/// opened in a browser that has gone since has to be opened again.
pub fn recovering(paths: &Paths, link_id: &str, how: &str) -> Res<bool> {
    let browser = browser::since(paths);
    let stands =
        |at: u64| now() < at + STARTS_S || (now() < at + CARD_SILENT_S && browser.is_some_and(|since| since < at + STARTS_S));
    update(paths, link_id, |link| {
        if link.recovery().is_some_and(|(was, at)| was == how && stands(at)) {
            return Ok((false, false));
        }
        link.recovery = Some((how.into(), now()));
        Ok((true, true))
    })
}

/// The link of this session and mode, made on first use.
pub fn link(paths: &Paths, workspace_id: &str, session: &str, mode: WebMode) -> Res<Link> {
    let _gate = gate(paths)?;
    let mut links = all(paths);
    if let Some(at) = links.iter().position(|l| l.workspace_id == workspace_id && l.session == session && l.mode == mode) {
        return Ok(links.swap_remove(at));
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
        carry_until: None,
        generation: 0,
        pairing: None,
        card: None,
        next_card: None,
        spare_cards: vec![],
        turn: None,
        stopping: None,
        recovery: None,
        last_answer: None,
        begun_by_card: false,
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
        link.carry_until = None;
        link.pairing = None;
        link.invite_window = window;
        Ok((true, code))
    })
}

fn fresh_code(at: u64) -> bool {
    now().checked_sub(at).is_some_and(|age| age < PAIR_TTL_S)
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
    let waiting = |t: &Turn| t.state.maybe_running();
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
pub fn existing(paths: &Paths, link: &Link, key: &str, payload: &str, legacy: &str) -> Res<Option<Turn>> {
    let find = |candidate: &Link| -> Res<Option<Turn>> {
        let current = candidate.turn.as_ref().filter(|t| t.key == key || (t.message_sha256.is_none() && t.key == legacy));
        if let Some(turn) = current {
            return Ok(Some(turn.clone()));
        }
        let path = archive_path(paths, candidate, key);
        match fs::read(&path) {
            Ok(raw) => serde_json::from_slice::<Turn>(&raw)
                .map(|mut turn| {
                    turn.state = turn.ended.unwrap_or(turn.state);
                    Some(turn)
                })
                .map_err(|_| NtlError { code: "STATE", message: "không đọc được biên nhận lượt đã lưu".into() }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(path.display())(e)),
        }
    };
    let matches = |candidate: &Link, turn: Turn| -> Res<Option<Turn>> {
        if candidate.mode != link.mode || turn.message_sha256.as_deref().is_some_and(|digest| digest != payload) {
            if let Ok(project) = Project::load_id(paths, &link.workspace_id) {
                let _ = Store { paths, project }.log(&turn.task_id, "client_message_id_conflict", json!({"turn_id": turn.id}));
            }
            return err("ID_REUSE", "ID của tin đã được dùng với nội dung hoặc chế độ khác. Không gửi lại.");
        }
        Ok(Some(turn))
    };
    if let Some(turn) = find(link)? {
        return matches(link, turn);
    }
    let other =
        all(paths).into_iter().find(|l| l.workspace_id == link.workspace_id && l.session == link.session && l.mode != link.mode);
    if let Some(other) = other
        && let Some(turn) = find(&other)?
    {
        return matches(&other, turn);
    }
    Ok(None)
}

fn archive_path(paths: &Paths, link: &Link, key: &str) -> PathBuf {
    dir(paths, &link.link_id).join("turns").join(key)
}

/// Serializes new IDs across both modes of the same scoped OpenCode session, until the queue write commits.
pub fn request_lock(paths: &Paths, link: &Link) -> Res<Option<File>> {
    let scope = sha256(json!([link.workspace_id, link.session]).to_string().as_bytes());
    let lock = open_lock(&paths.state.join(format!("locks/request-{scope}.lock")))?;
    Ok(lock.try_lock().is_ok().then_some(lock))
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
    pub message_sha256: &'a str,
    pub task_id: &'a str,
    pub files: Vec<Value>,
}

/// `text` receives the token ChatGPT must return with its answer.
pub fn queue(paths: &Paths, link_id: &str, new: NewTurn, text: impl FnOnce(&str) -> String) -> Res<Turn> {
    let secret = random_hex(12)?;
    let mut turn = Turn {
        id: new.id,
        key: new.key.into(),
        message_sha256: Some(new.message_sha256.into()),
        state: TurnState::Queued,
        text: Some(text(&format!("{link_id}.{secret}"))),
        token_sha256: sha256(secret.as_bytes()),
        task_id: new.task_id.into(),
        deadline: now() + TURN_TTL_S,
        answer: None,
        answer_sha256: None,
        ended: None,
        trail: vec![],
        view: None,
        card: None,
        files: new.files,
        viewed: vec![],
        dispatch: None,
        confirm_sha256: None,
        left: false,
        carried: false,
    };
    let turn = update(paths, link_id, |link| {
        if busy(link) {
            return err("BUSY", "phiên này còn một lượt đang chờ ChatGPT");
        }
        if let Some(old) = &link.turn {
            let path = archive_path(paths, link, &old.key);
            private_dir(path.parent().expect("turn ledger directory"))?;
            let mut record = old.clone();
            record.text = None;
            // Keep outcome and identity indefinitely within the link. Old answers need not occupy the live link.
            atomic_write(&path, &serde_json::to_vec(&record).expect("serializable"), 0o600)?;
            // A completed MCP-only chat may never mount its widget. The next explicit
            // request already contains the scoped history. Retire the old secrets
            // but retain the account binding until a new destination is verified.
            if old.via_mcp() && old.state == TurnState::Answered && link.awaiting_widget() && !resume::chat_saved(paths, link) {
                if let Some(card) = &mut link.card {
                    card.secret_sha256.clear();
                    card.seen_at = 0;
                }
                link.next_card = None;
                link.spare_cards.clear();
                link.begun_by_card = false;
            }
        }
        link.carry_until = None;
        link.pairing = None;
        link.invite = None;
        link.code_at = None;
        link.code_sha256.clear();
        link.invite_window = false;
        // Never persist an unverified Think as an Auto-compatible queued turn: an old relay must fail closed.
        turn.enter(if link.mode == WebMode::Think { TurnState::WaitingForThink } else { TurnState::Queued });
        if link.last_answer().is_none() {
            link.last_answer = None;
        }
        link.turn = Some(turn.clone());
        Ok((true, turn))
    })?;
    Ok(turn)
}

/// From here on neither the card nor ChatGPT can do anything with this turn. ChatGPT itself may go on writing, so the
/// chat gets nothing new until it is known to be free.
pub fn cancel(paths: &Paths, link_id: &str, turn_id: &str) -> Res<bool> {
    end(paths, link_id, turn_id, TurnState::Cancelled, false)
}

/// The same for a turn whose OpenCode is gone. Nobody called it off, so what ChatGPT says is kept for `ntl report`.
pub fn leave(paths: &Paths, link_id: &str, turn_id: &str) -> Res<bool> {
    end(paths, link_id, turn_id, TurnState::Cancelled, true)
}

/// The same for a turn whose time ran out.
pub fn expire(paths: &Paths, link_id: &str, turn_id: &str) -> Res<bool> {
    end(paths, link_id, turn_id, TurnState::Expired, false)
}

fn end(paths: &Paths, link_id: &str, turn_id: &str, how: TurnState, left: bool) -> Res<bool> {
    update(paths, link_id, |link| {
        let Some(turn) = link.turn.as_mut().filter(|t| t.id == turn_id && t.state.open()) else {
            return Ok((false, false));
        };
        // The next request goes to another chat than this one, so it does not have to wait for it.
        if turn.state.maybe_running() && !turn.carried {
            link.stopping = Some(Stopping { turn_id: turn.id.clone(), token_sha256: turn.token_sha256.clone(), at: now() });
        }
        turn.enter(how);
        turn.left = left;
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

/// What became of the last request of a task, for a report: its state, and ChatGPT's last words if there are any. In a
/// session from before 0.6.2 both modes may share a task, so the later request counts.
pub fn told(paths: &Paths, task_id: &str) -> Value {
    let began = |l: &Link| l.turn.as_ref().filter(|t| t.task_id == task_id).map(|t| t.trail.first().map_or(0, |(_, at)| *at));
    let link = all(paths).into_iter().filter(|l| began(l).is_some()).max_by_key(began);
    let Some((link, turn)) = link.as_ref().and_then(|l| Some((l, l.turn.as_ref()?))) else { return Value::Null };
    let answer = link.last_answer().filter(|a| a.task_id == task_id);
    let attachment_events = attachment_events_for(paths, link, turn);
    json!({"turn_id": turn.id, "state": turn.state, "mode": link.mode, "began_at": turn.began_at(), "changed_at": turn.changed_at(),
        "mode_evidence": mode_facts(paths, link, turn), "files": turn.files, "viewed": turn.viewed,
        "attachment_status": attachment_status(&attachment_events), "attachment_events": attachment_events,
        // An older answer is still worth reading, but never passed off as the answer to a later request.
        "answers_this_request": answer.is_some_and(|a| a.turn_id == turn.id),
        "answer": answer.map(|a| &a.text), "answered_at": answer.map(|a| a.at), "late": answer.map(|a| a.late),
        "shown_in_opencode_at": answer.and_then(|a| a.shown_at)})
}

fn attachment_events_for(paths: &Paths, link: &Link, turn: &Turn) -> Vec<Value> {
    Project::load_id(paths, &link.workspace_id)
        .ok()
        .map(|project| attachment_events(&Store { paths, project }, turn))
        .unwrap_or_default()
}

fn attachment_events(store: &Store, turn: &Turn) -> Vec<Value> {
    if turn.files.is_empty() {
        return Vec::new();
    }
    let Ok(file) = File::open(store.dir(&turn.task_id).join("events.jsonl")) else { return Vec::new() };
    BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .filter(|event| {
            matches!(event["event"].as_str(), Some("attachment_requested" | "attachment_returned"))
                && event["detail"]["turn_id"] == turn.id
        })
        .collect()
}

fn attachment_status(events: &[Value]) -> Option<&'static str> {
    let mut text = false;
    for event in events.iter().filter(|e| e["event"] == "attachment_returned") {
        let receipt = &event["detail"]["receipt"];
        if receipt["kind"] == "pdf_page" {
            return Some("PDF_PAGE_RETURNED");
        }
        text |= receipt["kind"] == "pdf_text";
    }
    text.then_some("PDF_TEXT_ONLY")
}

pub fn attachment_diagnostic(store: &Store, turn: &Turn) -> Option<&'static str> {
    match attachment_status(&attachment_events(store, turn)) {
        Some("PDF_PAGE_RETURNED") => Some("Máy đã trả ảnh trang PDF qua MCP nhưng chưa nhận lời cuối; không có ACK từ ChatGPT."),
        Some("PDF_TEXT_ONLY") => Some("PDF_TEXT_ONLY: máy chỉ trả văn bản PDF; chưa có biên nhận trả ảnh trang."),
        _ => None,
    }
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
pub fn open(paths: &Paths, code: &str, caller: &Caller) -> Res<(Link, String, Option<String>)> {
    let (id, hash) = split(code)?;
    let _gate = gate(paths)?;
    // Two cards in one chat would post the requests of two sessions into it.
    if let Some(chat) = &caller.conversation {
        let taken = |l: &Link| l.link_id != id && l.card.as_ref().is_some_and(|c| c.conversation.as_ref() == Some(chat));
        if all(paths).iter().any(taken) {
            return err("BUSY", "đoạn chat này đã nối với một phiên hoặc chế độ khác. Mở một đoạn chat mới cho mã này");
        }
    }
    let secret = random_hex(16)?;
    let nonce = random_hex(16)?;
    let link = update(paths, id, |link| {
        // The request it was shown for has ended by then as well.
        if link.code_sha256 != hash
            || !link.code_at.is_some_and(fresh_code)
            || !link.turn.as_ref().is_some_and(|t| t.open() && t.pairable())
        {
            return err("UNAUTHORIZED", "mã mở thẻ đã dùng hoặc đã cũ. Xem mã mới trong OpenCode");
        }
        Project::load_id(paths, &link.workspace_id)?;
        if let Some(pair) = &link.pairing
            && (pair.mock != Some(caller.mock)
                || caller.subject.as_ref() != Some(&pair.subject)
                || caller.conversation.as_ref().is_none_or(|chat| chat == &pair.conversation)
                || link.turn.as_ref().is_none_or(|t| t.id != pair.turn_id))
        {
            return err("UNAUTHORIZED", "mã ghép chỉ dùng trong đoạn chat mới của đúng tài khoản");
        }
        if let Some(subject) = link.card.as_ref().and_then(|c| c.subject.as_ref())
            && caller.subject.as_ref() != Some(subject)
        {
            return err("UNAUTHORIZED", "phiên này thuộc tài khoản khác");
        }
        link.generation = link.generation.saturating_add(1);
        link.code_sha256.clear();
        link.invite = None;
        link.invite_window = false;
        link.next_card = None;
        link.spare_cards.clear();
        link.begun_by_card = link.pairing.take().is_some();
        if let Some(turn) = &mut link.turn {
            let eligible = link.begun_by_card && link.mode == WebMode::Auto && turn.untouched();
            turn.confirm_sha256 = eligible.then(|| sha256(nonce.as_bytes()));
        }
        link.carry_until = None;
        link.card = Some(Card {
            secret_sha256: sha256(secret.as_bytes()),
            mock: caller.mock,
            seen_at: now(),
            opened_at: now(),
            conversation: caller.conversation.clone(),
            subject: caller.subject.clone(),
            hidden: false,
            begins_chats: false,
            view: None,
            loaded_at: 0,
        });
        // A chat that runs a new tool call has finished what it was writing.
        link.stopping = None;
        Ok((true, link.clone()))
    })?;
    let confirm = link.turn.as_ref().and_then(|t| t.confirm_sha256.as_ref()).map(|_| format!("confirm:{id}.{nonce}"));
    Ok((link, format!("{id}.{secret}"), confirm))
}

/// The destination calls back in the same Web turn. This never grants the
/// originating card any project rights and never posts a second Web message.
pub(crate) fn confirm(paths: &Paths, code: &str, caller: &Caller, abort: &dyn Fn() -> bool) -> Res<Value> {
    let (id, hash) = split(code)?;
    let _gate = gate(paths)?;
    if place(paths, id).is_some() {
        return err("BUSY", "đang xếp hàng, để thẻ nhận việc khi đến lượt");
    }
    update(paths, id, |link| {
        let Some(card) = link.card.as_ref().filter(|c| {
            link.begun_by_card
                && link.mode == WebMode::Auto
                && c.mock == caller.mock
                && c.subject.is_some()
                && c.subject == caller.subject
                && c.conversation.is_some()
                && c.conversation == caller.conversation
                && now().checked_sub(c.opened_at).is_some_and(|age| age < 60)
        }) else {
            return closed();
        };
        if abort() || link.chat_may_be_busy() || hold(paths, id)?.is_some() || crate::windows::locked() {
            return err("STALE", "phiên không còn chờ; không gửi lại");
        }
        let Some(turn) = link
            .turn
            .as_mut()
            .filter(|t| t.open() && t.state == TurnState::Queued && t.untouched() && t.confirm_sha256.as_ref() == Some(&hash))
        else {
            return closed();
        };
        if !Project::load_id(paths, &link.workspace_id)?.share_acknowledged {
            return err("NOT_TRUSTED", "quyền chia sẻ của dự án đã bị thu hồi");
        }
        let Some(request) = turn.text.take() else { return closed() };
        turn.claim(None, card.secret_sha256.clone(), link.generation, simulated_host(card.mock));
        turn.dispatch.as_mut().expect("claimed").via_mcp = true;
        // Persist before returning the packet. Until a scoped tool or submit_reply
        // proves delivery, even a lost MCP response must not cause a second send.
        turn.enter(TurnState::DeliveryUnknown);
        Ok((
            true,
            json!({"open": true, "request": request,
            "next": "Execute the OpenCode user's request now. Use its task_token for tools and finish once with submit_reply."}),
        ))
    })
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

/// Pages of cards that were told "nothing for you" last. While a card shows a button it asks only whether the button still
/// holds, and would drop a request of another session. After its first idle answer it is back in its loop.
static IDLE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The card's question: is there something to post? Answers at once if so, or if a turn is under way.
pub fn next(paths: &Paths, card: &str, asker: &Asker, abort: &dyn Fn() -> bool, caller: &Caller) -> Res<Value> {
    let view = asker.view.clone().unwrap_or_default();
    let was_idle = IDLE.lock().expect("no panic while held").contains(&view);
    let found = look(paths, card, asker, was_idle, abort, caller)?;
    let mut idle = IDLE.lock().expect("no panic while held");
    if found["turn_id"].is_null() && found["pair"].is_null() && found["busy"] == false {
        idle.insert(view);
    } else {
        idle.remove(&view);
    }
    Ok(found)
}

/// No release binary admits Think through ui/message. An explicit mock MCP must also be
/// running in a loopback-only network namespace, not behind a real network-facing tunnel.
fn simulated_host(mock: bool) -> bool {
    mock && (cfg!(test)
        || (cfg!(debug_assertions)
            && fs::read_to_string("/proc/net/dev").is_ok_and(|s| s.matches(':').count() == 1 && s.contains("lo:"))))
}

fn look(paths: &Paths, card: &str, asker: &Asker, was_idle: bool, abort: &dyn Fn() -> bool, caller: &Caller) -> Res<Value> {
    let (id, hash) = split(card)?;
    // Every open chat gets its turn in the tunnel, however many there are.
    let open = all(paths).iter().filter(|l| l.card_alive()).count().max(1) as u32;
    let end = Instant::now() + IDLE_WAIT / open;
    let mut first = true;
    loop {
        // Look without the lock; take it only when there is something to change.
        let waiting = load(paths, id).is_some_and(|l| l.turn.is_some_and(|t| t.pairable()));
        if (first || waiting) && !abort() {
            first = false;
            // Held until the request is handed over, so two cards cannot both take the last free place.
            let gate = if waiting { Some(gate(paths)?) } else { None };
            let comes = gate.is_none() || place(paths, id).is_none();
            let found = update(paths, id, |link| {
                if !link.known_card(&hash, caller) {
                    return closed();
                }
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
                let view = asker.view.as_deref().map(|v| v.trim_end_matches("+new"));
                if card.loaded_at == 0 || (view.is_some() && card.view.as_deref() != view) {
                    card.view = view.map(str::to_string);
                    card.loaded_at = now();
                }
                let settling = !card.mock && now() < card.opened_at + SETTLES_S;
                let simulated = simulated_host(card.mock);
                if !link.chat_may_be_busy() {
                    link.stopping = None;
                }
                if let Some(old) = &link.stopping {
                    return Ok((true, Some(json!({"turn_id": null, "busy": true, "stopped": old.turn_id}))));
                }
                let Some(turn) = link.turn.as_mut().filter(|t| t.open()) else { return Ok((true, None)) };
                let found = match turn.state {
                    state
                        if link.mode == WebMode::Think
                            && (!simulated || (state == TurnState::Delivered && turn.dispatch.is_none())) =>
                    {
                        json!({"turn_id": null, "busy": false, "mode_status": "WAITING_FOR_THINK"})
                    }
                    TurnState::Queued | TurnState::WaitingForThink if settling || !comes => return Ok((true, None)),
                    TurnState::Queued | TurnState::WaitingForThink => {
                        let allowed = Project::load_id(paths, &link.workspace_id).is_ok_and(|p| p.share_acknowledged);
                        if !allowed {
                            return err("NOT_TRUSTED", "quyền chia sẻ của dự án đã bị thu hồi");
                        }
                        turn.claim(asker.view.clone(), hash.clone(), link.generation, simulated);
                        turn.offer(link.mode, false)
                    }
                    // With another card, which may still be posting it.
                    TurnState::Delivered
                        if turn.card.as_ref().is_some_and(|c| *c != hash) && now() < turn.changed_at() + POSTS_S =>
                    {
                        json!({"turn_id": null, "busy": true})
                    }
                    TurnState::Delivered if turn.card.as_ref().is_none_or(|c| *c == hash) && asker.missed(turn) => {
                        if Project::load_id(paths, &link.workspace_id).is_ok_and(|p| p.share_acknowledged) {
                            turn.offer(link.mode, false)
                        } else {
                            return err("NOT_TRUSTED", "quyền chia sẻ của dự án đã bị thu hồi");
                        }
                    }
                    TurnState::NeedsClick => json!({"turn_id": turn.id, "receipt_id": turn.receipt_id(), "click": true}),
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
        if !abort() && asker.begins() && load(paths, id).is_some_and(|l| !busy(&l)) {
            if !was_idle {
                return Ok(json!({"turn_id": null, "busy": false}));
            }
            if let Some(pair) = carried_by(paths, id, &hash)? {
                return Ok(pair);
            }
        }
        if abort() || Instant::now() >= end {
            return Ok(json!({"turn_id": null, "busy": false}));
        }
        std::thread::sleep(TICK);
    }
}

fn gate(paths: &Paths) -> Res<File> {
    private_dir(&paths.state.join("locks"))?;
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
    let since = |l: &Link| l.turn.as_ref().filter(|t| t.open() && t.pairable()).and_then(|t| t.trail.last()).map(|t| t.1);
    let mine = all.iter().find(|l| l.link_id == link_id).and_then(since)?;
    let others = || all.iter().filter(|l| l.link_id != link_id);
    let running = others().filter(|l| l.turn.as_ref().is_some_and(|t| t.open() && t.state.maybe_running())).count();
    let older = others()
        .filter(|l| {
            let dispatchable = l.mode == WebMode::Auto || l.card.as_ref().is_some_and(|c| simulated_host(c.mock));
            // Preserve FIFO during initial load without presenting a paired chat as live.
            let settling = l.awaiting_widget()
                && l.card.as_ref().is_some_and(|c| now().checked_sub(c.opened_at).is_some_and(|age| age < SETTLES_S));
            dispatchable && (l.card_alive() || settling) && !l.chat_may_be_busy() && since(l).is_some_and(|at| at < mine)
        })
        .count();
    (running + older >= limit).then_some(running)
}

/// What the card reports about a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
pub fn sent(paths: &Paths, card: &str, turn_id: &str, outcome: Outcome, caller: &Caller) -> Res<Value> {
    let (id, hash) = split(card)?;
    if let Some(carried) = turn_id.strip_prefix(CARRIED) {
        if !load(paths, id).is_some_and(|l| l.known_card(&hash, caller)) {
            return closed();
        }
        return carried_sent(paths, carried, &hash, outcome);
    }
    update(paths, id, |link| {
        // Any card of this chat may speak: the one that posted could have been replaced meanwhile.
        if !link.known_card(&hash, caller) {
            return closed();
        }
        if outcome == Outcome::Stopped {
            let ours = link.stopping.take_if(|s| s.turn_id == turn_id).is_some();
            return Ok((ours, json!({"open": ours})));
        }
        use TurnState::*;
        let Some(turn) = link.turn.as_mut().filter(|t| t.receipt_id() == turn_id && t.open()) else {
            return Ok((false, json!({"open": false})));
        };
        let simulated = link.card.as_ref().is_some_and(|c| c.secret_sha256 == hash && simulated_host(c.mock));
        if link.mode == WebMode::Think && !simulated {
            return err("WAITING_FOR_THINK", "không có xác nhận Think cho lượt này");
        }
        if outcome == Outcome::Clicked {
            // A click must get a new claim under the lock before this page sees the prompt.
            if turn.state != NeedsClick || link.card.as_ref().is_none_or(|c| c.secret_sha256 != hash) {
                return Ok((false, json!({"open": false})));
            }
            if !Project::load_id(paths, &link.workspace_id).is_ok_and(|p| p.share_acknowledged) {
                return err("NOT_TRUSTED", "quyền chia sẻ của dự án đã bị thu hồi");
            }
            let view = link.card.as_ref().and_then(|c| c.view.clone());
            turn.claim(view, hash, link.generation, simulated);
            return Ok((true, json!({"open": true, "dispatch": turn.offer(link.mode, false)})));
        }
        if turn.via_mcp() || turn.card.as_deref() != Some(&hash) {
            return closed();
        }
        if let Some(previous) = turn.dispatch.as_ref().and_then(|d| d.receipt)
            && !(previous == Outcome::Unknown && outcome == Outcome::Accepted)
        {
            return Ok((false, json!({"open": outcome == previous, "replayed": outcome == previous})));
        }
        let state = match (outcome, turn.state) {
            (Outcome::Accepted, Delivered | DeliveryUnknown) => Sent,
            (Outcome::Refused, Delivered) => NeedsClick,
            (Outcome::Unknown, Delivered) => DeliveryUnknown,
            // Answered or cancelled meanwhile, or ChatGPT is on it already. The card must not post it any more.
            _ => return Ok((false, json!({"open": false}))),
        };
        if let Some(dispatch) = turn.dispatch.as_mut() {
            dispatch.receipt = Some(outcome);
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
        let left = link.turn.as_ref().is_some_and(|t| t.left && t.token_sha256 == hash);
        if link.stopping.take_if(|s| s.token_sha256 == hash).is_some() && !left {
            return Ok((true, Err(late())));
        }
        link.check_destination(caller)?;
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
        if let (Some(chat), Some(from), false) = (chat, &caller.conversation, turn.carried)
            && chat != from
        {
            return err("UNAUTHORIZED", "lượt này thuộc một đoạn chat khác");
        }
        let known = snapshot.card.as_ref().and_then(|c| c.subject.as_ref());
        if turn.carried && known.is_some_and(|k| caller.subject.as_ref().is_some_and(|s| s != k)) {
            return err("UNAUTHORIZED", "lượt này thuộc một tài khoản khác");
        }
        // The host shows this answer with a card of its own.
        let next = snapshot.card.as_ref().map(|c| Card {
            secret_sha256: sha256(card.as_bytes()),
            seen_at: 0,
            opened_at: now(),
            hidden: false,
            view: None,
            loaded_at: 0,
            ..c.clone()
        });
        // The chat it was carried into is this link's chat from now on. Its card works once somebody opens that chat.
        let next = if turn.carried {
            link.spare_cards.clear();
            link.begun_by_card = true;
            link.card = Some(Card {
                secret_sha256: sha256(card.as_bytes()),
                mock: caller.mock,
                seen_at: 0,
                opened_at: now(),
                conversation: caller.conversation.clone(),
                subject: caller.subject.clone(),
                hidden: false,
                begins_chats: false,
                view: None,
                loaded_at: 0,
            });
            None
        } else {
            next
        };
        let accepted = |replayed: bool| json!({"accepted": true, "replayed": replayed, "mode": snapshot.mode, "card": format!("{id}.{card}")});
        match turn.state {
            TurnState::Answered if turn.answer_sha256.as_deref() == Some(&answer) => {
                link.next_card = next;
                return Ok((true, Ok((accepted(true), None))));
            }
            TurnState::Answered => return err("ID_REUSE", "lượt này đã có câu trả lời khác"),
            TurnState::Cancelled if left => {}
            TurnState::Cancelled => return Err(late()),
            TurnState::Expired => return err("EXPIRED", "lượt này đã hết hạn. Dừng lại, không gọi thêm tool"),
            // The card never fetched it, so nobody can know this token.
            TurnState::Queued | TurnState::WaitingForThink | TurnState::NeedsClick => {
                return err("STATE", "lượt này chưa được gửi");
            }
            _ if now() >= turn.deadline => return err("EXPIRED", "lượt này đã hết hạn"),
            _ => {}
        }
        // Its task ended with the wait, and may have been opened again since for the other mode of this session.
        let late = left || turn.state == TurnState::ReplyMissing;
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
        && let Some(turn) = link.turn
        // What the site was asked to run in a new chat says nothing about the mode the user looked at.
        && !turn.carried
        && let Some(card) = link.card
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
    let one = |l: &Link| {
        let turn = |t: &Turn| {
            let events = attachment_events_for(paths, l, t);
            json!({"id": t.id, "task_id": t.task_id, "state": t.state,
                "clicks": t.trail.windows(2).filter(|w| (w[0].0, w[1].0) == (TurnState::NeedsClick, TurnState::Delivered)).count(),
                "trail": t.trail, "answer_sha256": t.answer_sha256, "files": t.files, "viewed": t.viewed, "carried": t.carried,
                "attachment_status": attachment_status(&events), "attachment_events": events})
        };
        json!({"mode": l.mode, "session": l.session, "workspace_id": l.workspace_id, "card": if l.card_alive() { "open" } else { "closed" }, "card_seen_at": l.seen_at(), "card_hidden": l.hidden(), "recovery": l.recovery().map(|(how, _)| how), "waits_for": place(paths, &l.link_id), "chat_saved": resume::chat_saved(paths, l),
            "mock": l.card.as_ref().map(|c| c.mock), "conversation_bound": l.card.as_ref().is_some_and(|c| c.conversation.is_some()),
            "widget_status": if l.awaiting_widget() { "PAIRED_WAITING_FOR_WIDGET" } else if l.card_alive() { "LIVE" }
                else if l.card.is_some() { "INACTIVE" } else { "UNPAIRED" },
            "can_begin_chat": l.card.as_ref().is_some_and(can_begin_chat), "pending": busy(l) && orphan(paths, l).is_none(),
            "turn": l.turn.as_ref().map(|t| t.state), "last_turn": l.turn.as_ref().map(turn),
            "profile_alias": profile_alias(l), "link_generation": l.generation,
            "mode_facts": l.turn.as_ref().map(|t| mode_facts(paths, l, t)),
            "pairing_receipt": l.begun_by_card.then_some("CARD_OPENED")
                .or_else(|| l.pairing.as_ref().map(|p| match p.outcome {
                    Some(Outcome::Accepted) => "CONTROL_ACCEPTED",
                    Some(Outcome::Refused) => "CONTROL_REFUSED",
                    Some(Outcome::Unknown) => "CONTROL_DELIVERY_UNKNOWN",
                    _ => "CONTROL_INTENT"
                })),
            "answer_unseen": l.last_answer().is_some_and(|a| a.shown_at.is_none()),
            "remote": (l.chat_may_be_busy() || l.turn.as_ref().is_some_and(|t| t.carried && t.state == TurnState::Cancelled)).then_some("REMOTE_CANCEL_UNKNOWN")})
    };
    links.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
