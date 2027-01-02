//! Task state machine. A task is one request bound to one project, one base commit and one worktree.
use crate::attach;
use crate::config::{Paths, Project, WebMode};
use crate::context;
use crate::evidence;
use crate::guard;
use crate::modes;
use crate::patch::{self, Change, Planned, Root};
use crate::policy;
use crate::probe;
use crate::relay;
use crate::runner::{self, Outcome, TestRun};
use crate::select::{self, Pick, Selection};
use crate::skills;
use crate::util::{Res, atomic_write, clip, err, git, git_text, io, now, private_dir, random_hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Making a worktree of a large repository takes seconds, and another session may be doing just that.
const PROJECT_WAIT: Duration = Duration::from_secs(30);
/// A cancelled test is killed at once; anything else that holds a task is a short write.
const CANCEL_WAIT: Duration = Duration::from_secs(15);
/// An MCP token sits in a chat transcript, so it lives shorter than its task and pays for a bounded number of calls.
const TOKEN_TTL_S: u64 = 3600;
const TOKEN_CALLS: u64 = 300;
const MAIN_CHANGED: &str = "repo gốc đã đổi sau commit gốc của task";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Status {
    Created,
    ContextReady,
    WaitingUser,
    Running,
    Testing,
    NeedsApproval,
    Paused,
    Done,
    Failed,
    Blocked,
}

impl Status {
    /// Occupies the single job slot of its session.
    pub fn active(self) -> bool {
        !matches!(self, Self::Paused | Self::Done | Self::Failed | Self::Blocked)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// The user pastes a packet into ChatGPT Web and saves the reply.
    Manual,
    /// ChatGPT Web calls `ntl mcp serve` through a tunnel.
    WebMcp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub content_sha256: String,
    pub result: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub changes: Vec<Change>,
    pub summary: String,
    pub approved: bool,
    pub applied: bool,
}

/// One message the user carried to ChatGPT. The mode is what they asked for; ntl cannot see what the site used.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    pub generation: u32,
    pub requested_mode: WebMode,
    pub confirmed_mode: String,
    pub confirmed_by: String,
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub schema_version: u32,
    pub task_id: String,
    pub workspace_id: String,
    pub worktree: PathBuf,
    pub base_sha: String,
    pub channel: Channel,
    pub requested_mode: WebMode,
    pub confirmed_mode: String,
    pub mode_source: String,
    pub status: Status,
    pub reason: String,
    pub created_at: u64,
    pub deadline: u64,
    /// Bumped after every completed write and every cancellation; replies to an older generation are refused.
    pub generation: u32,
    pub round: u32,
    pub files: Vec<String>,
    pub token_sha256: Option<String>,
    pub oc_session: Option<String>,
    pub rpc_request: Option<(String, String)>,
    pub receipts: BTreeMap<String, Receipt>,
    pub proposals: BTreeMap<String, Proposal>,
    pub runs: Vec<TestRun>,
    pub user_pastes: u32,
    #[serde(default)]
    pub turns: Vec<Turn>,
    #[serde(default)]
    pub token_deadline: Option<u64>,
    /// Generations that began with a follow-up request, stored as `request-<generation>.txt`.
    #[serde(default)]
    pub follow_ups: Vec<u32>,
    /// `round` when the current request began.
    #[serde(default)]
    pub round_base: u32,
    /// Status to return to when a follow-up is only answered. Cleared by the first write.
    #[serde(default)]
    pub resting: Option<Status>,
    /// path -> sha256 as last sent to this chat, so unchanged files are not sent again.
    #[serde(default)]
    pub sent: BTreeMap<String, String>,
    /// Why each of `files` was chosen, and which part of it is sent.
    #[serde(default)]
    pub picks: Vec<Pick>,
    /// The steps ChatGPT said it would take, for the user to read. Decides nothing.
    #[serde(default)]
    pub plan: Vec<String>,
    /// The skill whose text went with the current request.
    #[serde(default)]
    pub skill: Option<String>,
    /// path -> sha256 as `take` left it in the user's own tree. Finding that there again is no change of the user's.
    #[serde(default)]
    pub taken: BTreeMap<String, String>,
}

impl Task {
    /// The mode of the chat that works on it, when ChatGPT does so itself.
    fn web_mode(&self) -> Option<WebMode> {
        (self.channel == Channel::WebMcp).then_some(self.requested_mode)
    }
}

/// Written before the first byte of a patch lands, removed after the last. Its presence means "outcome unknown".
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    key: String,
    content_sha256: String,
    files: Vec<JournalFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct JournalFile {
    path: String,
    old_sha256: Option<String>,
    new_sha256: String,
    mode: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub schema_version: u32,
    pub task_id: String,
    pub base_sha: String,
    pub generation: u32,
    pub changes: Vec<Change>,
    pub tests: Vec<String>,
    pub summary: String,
}

pub struct StartOptions {
    pub request: String,
    pub channel: Channel,
    pub mode: Option<WebMode>,
    pub files: Vec<String>,
    pub confirmed: bool,
    pub oc_session: Option<String>,
    pub rpc_request: Option<(String, String)>,
}

pub struct Store<'a> {
    pub paths: &'a Paths,
    pub project: Project,
}

fn schema<T>(message: impl Into<String>) -> Res<T> {
    err("SCHEMA", message)
}

fn never() -> bool {
    false
}

fn check_request(request: &str) -> Res<&str> {
    let request = request.trim();
    if request.is_empty() || request.len() > 16 * 1024 {
        return schema("yêu cầu rỗng hoặc dài hơn 16 KiB");
    }
    if policy::has_secret(request) {
        return err("SECRET", "yêu cầu có vẻ chứa bí mật, đã chặn");
    }
    Ok(request)
}

impl Store<'_> {
    pub fn dir(&self, task_id: &str) -> PathBuf {
        self.paths.state.join("tasks").join(task_id)
    }

    /// Held while tasks of the project are made or cleaned up, never during a test or while anyone waits for a model.
    pub(crate) fn lock_project(&self) -> Res<File> {
        let path = self.paths.state.join("locks").join(&self.project.workspace_id);
        lock_file(&path, PROJECT_WAIT, "một thao tác khác đang chạy trên dự án này")
    }

    /// Held for the whole of any operation that changes this task, including its test run. Released by the kernel on crash.
    fn lock_task(&self, task_id: &str, wait: Duration) -> Res<File> {
        lock_file(&self.dir(task_id).join("lock"), wait, "một thao tác khác đang chạy trên task này")
    }

    /// The task as it is once nobody else changes it. A cancellation nobody carried out yet comes first.
    fn locked(&self, task_id: Option<&str>, session: Option<&str>) -> Res<(File, Task)> {
        let id = self.pick(task_id, session)?.task_id;
        let lock = self.lock_task(&id, Duration::ZERO)?;
        let mut task = self.load(&id)?;
        self.same_session(&task, session)?;
        if self.cancel_flag(&task).exists() {
            self.finish_cancel(&mut task)?;
        }
        Ok((lock, task))
    }

    /// Another task of the same session, or of the command line, that still occupies the slot. Auto and Think are two chats
    /// of one session, so work ChatGPT does itself leaves the other mode's slot free.
    fn rival<'t>(tasks: &'t [Task], session: Option<&str>, web: Option<WebMode>, than: &str) -> Option<&'t Task> {
        let apart =
            |t: &Task| session.is_some() && t.channel == Channel::WebMcp && web.is_some_and(|mode| t.requested_mode != mode);
        tasks.iter().find(|t| t.status.active() && t.oc_session.as_deref() == session && t.task_id != than && !apart(t))
    }

    /// The task one mode of a session works on, if it has one.
    pub fn of_mode(&self, session: Option<&str>, mode: WebMode) -> Option<String> {
        let mine = |t: &Task| session.is_some() && t.oc_session.as_deref() == session && t.requested_mode == mode;
        self.tasks().into_iter().find(mine).map(|t| t.task_id)
    }

    /// Work of this session in its other mode, so that nobody takes one patch for the other.
    fn beside(&self, task: &Task) -> Vec<Value> {
        let other =
            |t: &Task| t.oc_session.is_some() && t.oc_session == task.oc_session && t.requested_mode != task.requested_mode;
        let latest = self.tasks().into_iter().find(other);
        latest.iter().map(|t| json!({"task_id": t.task_id, "mode": t.requested_mode, "status": t.status})).collect()
    }

    pub fn save(&self, task: &Task) -> Res<()> {
        atomic_write(&self.dir(&task.task_id).join("state.json"), &serde_json::to_vec_pretty(task).expect("serializable"), 0o600)
    }

    pub fn load(&self, task_id: &str) -> Res<Task> {
        if task_id.is_empty() || !task_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return err("STATE", "task_id sai định dạng");
        }
        let path = self.dir(task_id).join("state.json");
        let Ok(bytes) = fs::read(&path) else {
            return err("STATE", format!("không có task {task_id}"));
        };
        let task: Task = serde_json::from_slice(&bytes)
            .map_err(|e| crate::util::NtlError { code: "STATE", message: format!("{}: {e}", path.display()) })?;
        if task.workspace_id != self.project.workspace_id {
            return err("UNAUTHORIZED", format!("task {task_id} thuộc dự án khác"));
        }
        Ok(task)
    }

    pub fn tasks(&self) -> Vec<Task> {
        let Ok(entries) = fs::read_dir(self.paths.state.join("tasks")) else { return vec![] };
        let mut tasks: Vec<Task> = entries.flatten().filter_map(|e| self.load(e.file_name().to_str()?).ok()).collect();
        tasks.sort_by(|a, b| (b.created_at, &b.task_id).cmp(&(a.created_at, &a.task_id)));
        tasks
    }

    /// The named task, else this OpenCode session's own, else the active one, else the most recent. With several active
    /// ones and none of them the caller's, only the caller can say which is meant.
    pub fn pick(&self, task_id: Option<&str>, session: Option<&str>) -> Res<Task> {
        if let Some(id) = task_id {
            return self.load(id);
        }
        let mut tasks = self.tasks();
        if tasks.is_empty() {
            return err("STATE", "dự án chưa có task nào. Chạy: ntl pack \"yêu cầu\"");
        }
        let mine = |t: &Task| t.oc_session.as_deref() == session;
        let manual = |t: &Task| mine(t) && t.status.active() && t.channel == Channel::Manual;
        // With Auto and Think in one session, "the task" is the one of the last request, not whichever is still open.
        let last = session.and_then(|s| relay::last_task(self.paths, s));
        let own = (tasks.iter().position(manual))
            .or_else(|| tasks.iter().position(|t| mine(t) && Some(&t.task_id) == last.as_ref()))
            .or_else(|| tasks.iter().position(|t| mine(t) && t.status.active()))
            .or_else(|| tasks.iter().position(mine).filter(|_| session.is_some()));
        let active: Vec<usize> = (0..tasks.len()).filter(|&i| tasks[i].status.active()).collect();
        let at = match (own, &active[..]) {
            (Some(at), _) => at,
            (None, []) => 0,
            (None, [one]) => *one,
            _ => {
                let ids: Vec<&str> = active.iter().map(|&i| tasks[i].task_id.as_str()).collect();
                return err("NEEDS_CONFIRM", format!("có nhiều task đang mở, chọn một bằng --task: {}", ids.join(", ")));
            }
        };
        Ok(tasks.swap_remove(at))
    }

    /// Append-only log: identifiers, hashes and outcomes only, never source text or requests.
    /// When something last happened in a task, in seconds.
    pub fn last_event(&self, task_id: &str) -> u64 {
        let at = fs::metadata(self.dir(task_id).join("events.jsonl")).and_then(|m| m.modified()).ok();
        at.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or_else(now, |d| d.as_secs())
    }

    pub fn log(&self, task_id: &str, event: &str, detail: Value) -> Res<()> {
        self.append_event(task_id, event, detail).map(|_| ())
    }

    fn append_event(&self, task_id: &str, event: &str, detail: Value) -> Res<File> {
        let path = self.dir(task_id).join("events.jsonl");
        let mut file = OpenOptions::new().create(true).append(true).mode(0o600).open(&path).map_err(io(path.display()))?;
        let mut record = serde_json::to_vec(&json!({"at": now(), "event": event, "detail": detail})).expect("serializable");
        record.push(b'\n');
        file.write_all(&record).map_err(io(path.display()))?;
        Ok(file)
    }

    /// Recheck under the task lock after rendering; a late result must not outlive its authorization.
    pub(crate) fn attachment_returned(&self, token: &str, turn_id: Option<&str>, receipt: Value) -> Res<()> {
        let id = token.split_once('.').map_or("", |(id, _)| id);
        let (_lock, task) = self.locked(Some(id), None)?;
        self.check_mcp_token(&task, token)?;
        self.append_event(id, "attachment_returned", json!({"turn_id": turn_id, "receipt": receipt}))?
            .sync_data()
            .map_err(io("biên nhận tệp đính kèm"))
    }

    pub fn start(&mut self, options: StartOptions) -> Res<Value> {
        let project_lock = self.lock_project()?;
        if self.project.share_acknowledged && !Project::load_id(self.paths, &self.project.workspace_id)?.share_acknowledged {
            return err("UNAUTHORIZED", "quyền chia sẻ vừa bị thu hồi");
        }
        let request = check_request(&options.request)?;
        let tasks = self.tasks();
        if let Some((id, hash)) = &options.rpc_request
            && let Some(task) = tasks.iter().find(|t| t.rpc_request.as_ref().is_some_and(|(i, _)| i == id))
        {
            if task.rpc_request.as_ref().is_some_and(|(_, h)| h == hash) {
                return Ok(self.describe_start(task, true));
            }
            return err("ID_REUSE", "request_id đã dùng cho yêu cầu khác");
        }
        // Sessions never inherit each other's choice; only the CLI, which has no session, reuses the last one.
        let mode = options.mode.unwrap_or_else(|| {
            if let Some(only) = crate::settings::load(self.paths).only_mode() {
                return only;
            }
            match options.oc_session.as_deref() {
                Some(session) => modes::selected(self.paths, session),
                None => self.project.last_mode,
            }
            .unwrap_or(WebMode::Think)
        });
        modes::check(self.paths, mode)?;
        let web = (options.channel == Channel::WebMcp).then_some(mode);
        if let Some(task) = Self::rival(&tasks, options.oc_session.as_deref(), web, "") {
            return err("BUSY", format!("task {} đang ở {:?}. Dùng ntl cancel hoặc hoàn tất trước", task.task_id, task.status));
        }
        let root = &self.project.root;
        let Ok(base_sha) = git_text(root, &["rev-parse", "--verify", "HEAD^{commit}"]) else {
            return err("NO_GIT", "repo chưa có commit. Tạo bản thử: git add -A && git commit -m base");
        };
        let selection = Self::choose(root, request, &options.files, options.channel)?;
        let files: Vec<String> = selection.picks.iter().map(|p| p.path.clone()).collect();
        let skipped = left_out(&selection);
        if !options.confirmed && !self.project.share_acknowledged {
            let scope = match options.channel {
                Channel::Manual => format!("Các tệp sẽ nằm trong gói gửi ChatGPT Web:\n{}", listing(&selection)),
                Channel::WebMcp => "ChatGPT Web sẽ được đọc mọi tệp tracked không nhạy cảm của dự án này.".to_string(),
            };
            return err("NEEDS_CONFIRM", format!("{scope}\nChưa có gì được gửi. Chạy lại với --yes để đồng ý."));
        }
        let dirty = !git(root, &["status", "--porcelain", "--untracked-files=no"])?.is_empty();
        let task_id = random_hex(8)?;
        let worktree = self.paths.state.join("worktrees").join(&task_id);
        private_dir(&self.dir(&task_id))?;
        let wt = worktree.to_string_lossy().into_owned();
        if let Err(e) = git(root, &["-c", "checkout.workers=0", "worktree", "add", "--quiet", "--detach", &wt, &base_sha]) {
            let _ = fs::remove_dir_all(self.dir(&task_id));
            return Err(e);
        }
        let mut task = Task {
            schema_version: 1,
            task_id,
            workspace_id: self.project.workspace_id.clone(),
            worktree,
            base_sha,
            channel: options.channel,
            requested_mode: mode,
            confirmed_mode: "unknown".into(),
            mode_source: "none".into(),
            status: Status::Created,
            reason: if dirty {
                "thay đổi chưa commit ở repo gốc không nằm trong bản thử".into()
            } else {
                String::new()
            },
            created_at: now(),
            deadline: now() + self.project.task_ttl_s,
            generation: 1,
            round: 0,
            files,
            token_sha256: None,
            oc_session: options.oc_session,
            rpc_request: options.rpc_request,
            receipts: BTreeMap::new(),
            proposals: BTreeMap::new(),
            runs: vec![],
            user_pastes: 0,
            turns: vec![],
            token_deadline: None,
            follow_ups: vec![],
            round_base: 0,
            resting: None,
            sent: BTreeMap::new(),
            picks: selection.picks,
            plan: vec![],
            skill: None,
            taken: BTreeMap::new(),
        };
        atomic_write(&self.dir(&task.task_id).join("request.txt"), request.as_bytes(), 0o600)?;
        let _lock = self.lock_task(&task.task_id, Duration::ZERO)?;
        self.save(&task)?;
        self.log(&task.task_id, "created", json!({"base_sha": task.base_sha, "channel": task.channel, "requested_mode": mode}))?;
        // `ntl init` may have changed the record since this process read it.
        self.project = Project::load_id(self.paths, &self.project.workspace_id)?;
        self.project.share_acknowledged = true;
        self.project.last_mode = Some(mode);
        self.project.save(self.paths)?;
        drop(project_lock);
        let ready = (|| {
            if task.channel == Channel::Manual {
                self.run_tests(&mut task, None, None, &never)?;
            }
            if task.status == Status::Paused {
                return Ok(());
            }
            self.set(&mut task, Status::ContextReady)?;
            self.issue_packet(&mut task, true)
        })();
        if let Err(e) = ready {
            // Do not leave a half-prepared task holding the session's only job slot.
            task.reason = e.message.clone();
            self.set(&mut task, Status::Blocked)?;
            return Err(e);
        }
        let mut result = self.describe_start(&task, false);
        result["skipped"] = json!(skipped);
        Ok(result)
    }

    fn choose(root: &Path, request: &str, files: &[String], channel: Channel) -> Res<Selection> {
        match (channel, files) {
            // ChatGPT asks for what it needs, one file at a time.
            (Channel::WebMcp, _) => Ok(Selection::default()),
            (Channel::Manual, []) => select::automatic(root, request),
            (Channel::Manual, files) => Ok(Selection { picks: select::explicit(root, files)?, skipped: vec![] }),
        }
    }

    /// What a packet for this request would contain. Creates nothing.
    pub fn preview(&self, request: &str, files: &[String]) -> Res<Value> {
        let selection = Self::choose(&self.project.root, check_request(request)?, files, Channel::Manual)?;
        Ok(json!({"dry_run": true, "selection": selection.picks, "skipped": left_out(&selection), "sent": "chưa gửi gì"}))
    }

    /// Add files, or more lines of a file, to the packet the user is working with. Same turn, same task.
    pub fn more(&self, specs: &[String], task_id: Option<&str>, session: Option<&str>) -> Res<Value> {
        let (_lock, mut task) = self.locked(task_id, session)?;
        self.writable(&task, session, &[Status::WaitingUser])?;
        if task.channel != Channel::Manual {
            return err("STATE", "task MCP tự đọc tệp bằng read_slice");
        }
        if specs.is_empty() {
            return err("SCHEMA", "cần ít nhất một tệp, ví dụ src/a.rs:100-200");
        }
        let before = task.clone();
        for new in select::explicit(&task.worktree, specs)? {
            match task.picks.iter_mut().find(|p| p.path == new.path) {
                Some(old) if old.lines.is_empty() => {}
                Some(old) if new.lines.is_empty() => old.lines.clear(),
                Some(old) => old.lines = select::merge([old.lines.clone(), new.lines].concat()),
                None => task.picks.push(new),
            }
        }
        task.files = task.picks.iter().map(|p| p.path.clone()).chain(task.files).collect();
        task.files.sort();
        task.files.dedup();
        if let Err(e) = self.issue_packet(&mut task, false) {
            self.save(&before)?;
            return Err(e);
        }
        Ok(self.describe_start(&task, false))
    }

    fn set(&self, task: &mut Task, status: Status) -> Res<()> {
        task.status = status;
        self.save(task)
    }

    /// Every request of the task, oldest first. The last one is current.
    pub fn requests(&self, task: &Task) -> Res<Vec<String>> {
        let files = std::iter::once("request.txt".to_string()).chain(task.follow_ups.iter().map(|g| format!("request-{g}.txt")));
        files.map(|f| fs::read_to_string(self.dir(&task.task_id).join(&f)).map_err(io(f))).collect()
    }

    /// `full` repeats every file, for a chat that has not seen the earlier packets.
    fn issue_packet(&self, task: &mut Task, full: bool) -> Res<()> {
        let requests = self.requests(task)?;
        let packet = match task.channel {
            Channel::Manual => {
                if full {
                    task.sent.clear();
                }
                let (packet, sent) = context::packet(self, task, &requests)?;
                task.sent.extend(sent);
                packet
            }
            Channel::WebMcp => {
                let secret = random_hex(24)?;
                task.token_sha256 = Some(sha256(secret.as_bytes()));
                task.token_deadline = Some(now() + TOKEN_TTL_S);
                let _ = fs::remove_file(self.calls_path(&task.task_id));
                let kind = if fs::canonicalize(probe::root(self.paths)).is_ok_and(|root| root == self.project.root) {
                    evidence::Kind::Verification
                } else {
                    evidence::Kind::Product
                };
                let nonce = evidence::issue(self.paths, &self.project.workspace_id, &task.task_id, task.generation, kind)?;
                let skill = skills::choose(self.paths, &self.project, requests.last().map_or("", String::as_str));
                task.skill = skill.as_ref().map(|s| format!("{} {} ({})", s.id, s.version, s.why));
                let token = format!("{}.{secret}", task.task_id);
                context::mcp_prompt(self, task, &requests, &token, &nonce, full, skill.as_ref())?
            }
        };
        // A new message proves nothing about the mode the previous one ran in.
        task.confirmed_mode = "unknown".into();
        task.mode_source = "none".into();
        task.turns.retain(|t| t.generation != task.generation);
        task.turns.push(Turn {
            generation: task.generation,
            requested_mode: task.requested_mode,
            confirmed_mode: task.confirmed_mode.clone(),
            confirmed_by: task.mode_source.clone(),
            at: now(),
        });
        atomic_write(&self.packet_path(task), packet.as_bytes(), 0o600)?;
        self.log(
            &task.task_id,
            "packet",
            json!({"generation": task.generation, "bytes": packet.len(), "sha256": sha256(packet.as_bytes())}),
        )?;
        self.set(task, Status::WaitingUser)
    }

    /// Continue a finished task in the same worktree. The new packet carries a summary built from ntl's own records.
    /// ntl cannot know whether the user pastes it into the same chat; `full` is for when they do not.
    pub fn follow(
        &self,
        request: &str,
        mode: Option<WebMode>,
        full: bool,
        task_id: Option<&str>,
        session: Option<&str>,
    ) -> Res<Value> {
        let request = check_request(request)?;
        let (_lock, mut task) = self.locked(task_id, session)?;
        if let Some(other) = Self::rival(&self.tasks(), task.oc_session.as_deref(), task.web_mode(), &task.task_id) {
            return err("BUSY", format!("task {} đang hoạt động", other.task_id));
        }
        let ended = matches!(task.status, Status::Done | Status::Failed)
            // Between two turns of `ntl open --web` a task has no token, whatever state the last answer left it in.
            || (session.is_some() && task.channel == Channel::WebMcp && task.token_sha256.is_none())
            || (task.status == Status::NeedsApproval && task.channel == Channel::Manual);
        if !ended {
            return err("STATE", format!("task đang ở {:?}, chỉ hỏi tiếp khi task đã xong", task.status));
        }
        if !task.worktree.is_dir() {
            return err("NOT_FOUND", "worktree của task đã bị dọn, hãy tạo task mới");
        }
        let mode = mode.or_else(|| session.and_then(|s| modes::selected(self.paths, s))).unwrap_or(task.requested_mode);
        modes::check(self.paths, mode)?;
        self.refresh_index(&task);
        let before = task.clone();
        task.generation += 1;
        task.follow_ups.push(task.generation);
        task.requested_mode = mode;
        task.round_base = task.round;
        task.plan.clear();
        task.resting = Some(task.status);
        task.deadline = now() + self.project.task_ttl_s;
        task.reason = String::new();
        let file = self.dir(&task.task_id).join(format!("request-{}.txt", task.generation));
        atomic_write(&file, request.as_bytes(), 0o600)?;
        if let Err(e) = self.issue_packet(&mut task, full) {
            // For example a packet over the size limit: the finished task stays as it was.
            self.save(&before)?;
            return Err(e);
        }
        self.log(&task.task_id, "follow_up", json!({"generation": task.generation, "requested_mode": mode}))?;
        let mut result = self.describe_start(&task, false);
        result["history"] = json!("local");
        Ok(result)
    }

    /// ChatGPT gave its answer for this turn: nothing it still holds may touch the task. Returns the status that stays.
    pub fn end_web_turn(&self, task_id: &str) -> Res<Status> {
        let (_lock, mut task) = self.locked(Some(task_id), None)?;
        task.token_sha256 = None;
        let mut status = task.status;
        if status.active() && status != Status::NeedsApproval && task.resting.is_some_and(|r| r != Status::Done) {
            // Work that ended red may be green by now without a change, say because of a tool that was missing.
            self.settle(&mut task)?;
            if task.status == Status::Done {
                status = Status::Done;
            }
        }
        if status.active() && status != Status::NeedsApproval {
            status = task.resting.unwrap_or(Status::Paused);
            task.reason = if status == Status::Done {
                "lượt này chỉ trả lời. Bản vá trước đó vẫn đạt mọi test".into()
            } else {
                "ChatGPT đã trả lời, chưa có bản vá nào đạt test ở lượt này".into()
            };
        }
        task.resting = None;
        attach::clear(&self.dir(task_id).join("attach"));
        self.set(&mut task, status)?;
        self.log(&task.task_id, "answered", json!({"generation": task.generation}))?;
        Ok(status)
    }

    fn calls_path(&self, task_id: &str) -> PathBuf {
        self.dir(task_id).join("calls")
    }

    pub fn packet_path(&self, task: &Task) -> PathBuf {
        self.dir(&task.task_id).join(format!("packet-{}.txt", task.generation))
    }

    fn describe_start(&self, task: &Task, replayed: bool) -> Value {
        json!({
            "task_id": task.task_id, "status": task.status, "channel": task.channel, "generation": task.generation,
            "base_sha": task.base_sha, "requested_mode": task.requested_mode, "confirmed_mode": task.confirmed_mode,
            "files": task.files, "selection": task.picks, "packet": self.packet_path(task), "note": task.reason, "replayed": replayed,
            "baseline": task.runs.iter().filter(|r| r.tree == sha256(b"")).map(brief).collect::<Vec<_>>(),
        })
    }

    fn cancel_flag(&self, task: &Task) -> PathBuf {
        self.dir(&task.task_id).join("cancel")
    }

    /// Gate for every write: right session, no unresolved crash, not expired, right state.
    fn writable(&self, task: &Task, session: Option<&str>, allowed: &[Status]) -> Res<()> {
        self.same_session(task, session)?;
        if self.dir(&task.task_id).join("journal.json").exists() {
            return err("RECOVERY", "lần ghi trước chưa rõ kết quả. Chạy: ntl resume");
        }
        if now() > task.deadline {
            return err("EXPIRED", "task đã hết hạn. Chạy: ntl resume");
        }
        if !allowed.contains(&task.status) {
            return err("STATE", format!("không ghi được khi task ở {:?}. {}", task.status, task.reason));
        }
        Ok(())
    }

    /// `None` is the local CLI user. An OpenCode session may only touch tasks it started.
    fn same_session(&self, task: &Task, session: Option<&str>) -> Res<()> {
        match (session, &task.oc_session) {
            (Some(caller), Some(owner)) if caller != owner => err("SESSION", "task thuộc phiên OpenCode khác"),
            _ => Ok(()),
        }
    }

    fn receipt(task: &Task, key: &str, hash: &str) -> Res<Option<Value>> {
        match task.receipts.get(key) {
            Some(r) if r.content_sha256 == hash => {
                let mut result = r.result.clone();
                result["replayed"] = json!(true);
                Ok(Some(result))
            }
            Some(_) => err("ID_REUSE", "cùng ID nhưng nội dung khác, từ chối"),
            None => Ok(None),
        }
    }

    pub fn apply(&self, bytes: &[u8], dry_run: bool, session: Option<&str>, attested: Option<WebMode>) -> Res<Value> {
        let response = parse_response(bytes)?;
        let (_lock, mut task) = self.locked(Some(&response.task_id), session)?;
        if task.channel != Channel::Manual {
            return err("STATE", "task này dùng MCP, không nhận phản hồi dán tay");
        }
        let hash = sha256(&serde_json::to_vec(&response).expect("serializable"));
        let key = format!("response:{}", response.generation);
        if let Some(done) = Self::receipt(&task, &key, &hash)? {
            return Ok(done);
        }
        if response.base_sha != task.base_sha {
            return err("STALE", "base_sha không khớp task");
        }
        if response.generation != task.generation {
            return err("STALE", format!("phản hồi cho lượt {}, task đang ở lượt {}", response.generation, task.generation));
        }
        for id in &response.tests {
            self.project.test(id)?;
        }
        self.writable(&task, session, &[Status::WaitingUser])?;
        let resting = task.resting.filter(|_| response.changes.is_empty());
        let planned = match resting {
            Some(_) => vec![],
            None => patch::plan(&Root::open(&task.worktree)?, &self.project, &response.changes)?,
        };
        if dry_run {
            return Ok(
                json!({"dry_run": true, "task_id": task.task_id, "changes": describe(&planned), "summary": policy::redact(&response.summary)}),
            );
        }
        if let Some(mode) = attested {
            task.confirmed_mode = json!(mode).as_str().unwrap_or("unknown").into();
            task.mode_source = "user_attested".into();
            if let Some(turn) = task.turns.last_mut() {
                turn.confirmed_mode = task.confirmed_mode.clone();
                turn.confirmed_by = task.mode_source.clone();
            }
        }
        task.user_pastes += 1;
        if let Some(status) = resting {
            return self.answer(&mut task, key, hash, status, &response.summary);
        }
        self.commit(&mut task, &key, &hash, &planned)?;
        self.finish_round(&mut task, &key)
    }

    /// A follow-up reply without changes. The text is ChatGPT's; the evidence beside it is ntl's.
    fn answer(&self, task: &mut Task, key: String, hash: String, status: Status, text: &str) -> Res<Value> {
        task.generation += 1;
        task.resting = None;
        task.reason = "đã nhận câu trả lời, mã không đổi".into();
        let tree = self.tree(task)?;
        let result = json!({
            "applied": false, "answered": true, "task_id": task.task_id, "generation": task.generation, "status": status,
            "reason": task.reason, "answer": policy::redact(text), "changed_lines": self.changed_lines(task)?,
            "tests": task.runs.iter().filter(|r| r.tree == tree).map(brief).collect::<Vec<_>>(),
        });
        task.receipts.insert(key, Receipt { content_sha256: hash, result: result.clone() });
        self.set(task, status)?;
        self.log(&task.task_id, "answered", json!({"generation": task.generation}))?;
        Ok(result)
    }

    /// Line ranges of the current diff, numbered as in the new files.
    pub fn changed_lines(&self, task: &Task) -> Res<Vec<Value>> {
        let args = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-renames", "-U0", &task.base_sha, "--"];
        let diff = String::from_utf8_lossy(&git(&task.worktree, &args)?).into_owned();
        let mut files: Vec<(&str, Vec<String>)> = vec![];
        for line in diff.lines() {
            if let Some(path) = line.strip_prefix("+++ b/") {
                files.push((path.trim_end_matches('\t'), vec![]));
            } else if let Some((_, rest)) = line.strip_prefix("@@ -").and_then(|l| l.split_once(" +"))
                && let Some((_, ranges)) = files.last_mut()
            {
                let range = rest.split(' ').next().unwrap_or("");
                let (start, count) = range.split_once(',').unwrap_or((range, "1"));
                let (start, count) = (start.parse::<usize>().unwrap_or(0), count.parse::<usize>().unwrap_or(1));
                ranges.push(match count {
                    0 => format!("xóa sau {start}"),
                    1 => start.to_string(),
                    n => format!("{start}-{}", start + n - 1),
                });
            }
        }
        Ok(files.into_iter().map(|(path, lines)| json!({"path": path, "lines": lines})).collect())
    }

    fn check_round(&self, task: &Task) -> Res<()> {
        if task.round - task.round_base >= self.project.max_rounds {
            return err("LIMIT", format!("đã hết {} vòng sửa", self.project.max_rounds));
        }
        Ok(())
    }

    /// Journal, write, record. A crash at any point leaves either no journal or one that `resume` can classify.
    fn commit(&self, task: &mut Task, key: &str, hash: &str, planned: &[Planned]) -> Res<()> {
        self.check_round(task)?;
        // The last moment to stop. Once the first file is written the rest follows, and the cancellation comes after.
        if self.cancel_flag(task).exists() {
            self.finish_cancel(task)?;
            return err("STATE", "người dùng đã hủy, chưa ghi gì");
        }
        let dir = self.dir(&task.task_id);
        let backups = dir.join("backup");
        private_dir(&backups)?;
        let mut files = vec![];
        for (i, p) in planned.iter().enumerate() {
            if let Some(old) = &p.old {
                atomic_write(&backups.join(i.to_string()), old, 0o600)?;
            }
            files.push(JournalFile {
                path: p.path.clone(),
                old_sha256: p.old.as_deref().map(sha256),
                new_sha256: sha256(&p.new),
                mode: p.mode,
            });
        }
        let journal = Journal { key: key.into(), content_sha256: hash.into(), files };
        let journal_path = dir.join("journal.json");
        self.set(task, Status::Running)?;
        atomic_write(&journal_path, &serde_json::to_vec(&journal).expect("serializable"), 0o600)?;
        let root = Root::open(&task.worktree)?;
        for (p, j) in planned.iter().zip(&journal.files) {
            root.write(&p.path, j.old_sha256.as_deref(), &p.new, p.mode)?;
            if std::env::var_os("NTL_FAULT").is_some_and(|v| v == "after-first-write") && cfg!(debug_assertions) {
                std::process::exit(86);
            }
        }
        self.accept(task, &journal)
    }

    fn accept(&self, task: &mut Task, journal: &Journal) -> Res<()> {
        for f in journal.files.iter().filter(|f| f.old_sha256.is_none()) {
            git(&task.worktree, &["add", "--intent-to-add", "--", &f.path])?;
        }
        let files: Vec<Value> = journal
            .files
            .iter()
            .map(|f| json!({"path": f.path, "old_sha256": f.old_sha256, "new_sha256": f.new_sha256}))
            .collect();
        task.generation += 1;
        task.round += 1;
        task.resting = None;
        let result =
            json!({"applied": true, "task_id": task.task_id, "generation": task.generation, "round": task.round, "files": files});
        self.log(&task.task_id, "applied", result.clone())?;
        task.receipts.insert(journal.key.clone(), Receipt { content_sha256: journal.content_sha256.clone(), result });
        self.save(task)?;
        let _ = fs::remove_file(self.dir(&task.task_id).join("journal.json"));
        let _ = fs::remove_dir_all(self.dir(&task.task_id).join("backup"));
        Ok(())
    }

    fn finish_round(&self, task: &mut Task, key: &str) -> Res<Value> {
        self.run_tests(task, None, None, &never)?;
        self.settle(task)?;
        if task.status == Status::WaitingUser {
            self.issue_packet(task, false)?;
        }
        let ran = task.runs.iter().rev().take_while(|r| Some(&r.tree) == task.runs.last().map(|l| &l.tree)).count();
        let runs: Vec<Value> = task.runs[task.runs.len() - ran..].iter().map(brief).collect();
        let receipt = task.receipts.get_mut(key).expect("inserted by accept");
        receipt.result["status"] = json!(task.status);
        receipt.result["reason"] = json!(task.reason);
        receipt.result["tests"] = json!(runs);
        if task.status == Status::WaitingUser {
            receipt.result["next_packet"] = json!(self.dir(&task.task_id).join(format!("packet-{}.txt", task.generation)));
        }
        let result = receipt.result.clone();
        self.save(task)?;
        Ok(result)
    }

    /// Files checked out in the same second as the index was written look possibly modified to Git, which then hashes
    /// all of them for every diff. One refresh in a later second ends that. Callers hold the task's lock, so this never
    /// takes `index.lock` from a write.
    fn refresh_index(&self, task: &Task) {
        let index = fs::read_to_string(task.worktree.join(".git"))
            .ok()
            .and_then(|link| Some(PathBuf::from(link.strip_prefix("gitdir: ")?.trim()).join("index")));
        let written = index.and_then(|i| fs::metadata(i).ok()).and_then(|m| u64::try_from(m.mtime()).ok());
        if written.is_some_and(|at| at <= task.created_at) && now() > task.created_at {
            let _ = git(&task.worktree, &["update-index", "-q", "--refresh"]);
        }
    }

    pub fn tree(&self, task: &Task) -> Res<String> {
        Ok(sha256(&self.raw_diff(task)?))
    }

    fn raw_diff(&self, task: &Task) -> Res<Vec<u8>> {
        git(&task.worktree, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", &task.base_sha, "--"])
    }

    pub fn diff(&self, task: &Task) -> Res<String> {
        Ok(self.diff_and_tree(task)?.0)
    }

    pub fn diff_and_tree(&self, task: &Task) -> Res<(String, String)> {
        let raw = self.raw_diff(task)?;
        Ok((String::from_utf8_lossy(&raw).into_owned(), sha256(&raw)))
    }

    /// Run one test, or every allowlisted test, on a disposable copy of the worktree. The cancel flag ends the task;
    /// `abort` ends only this run.
    fn run_tests(&self, task: &mut Task, only: Option<&str>, limit: Option<Duration>, abort: &dyn Fn() -> bool) -> Res<()> {
        let specs = match only {
            Some(id) => vec![self.project.test(id)?],
            None => self.project.tests.iter().collect(),
        };
        self.refresh_index(task);
        let before = task.status;
        self.set(task, Status::Testing)?;
        let tree = self.tree(task)?;
        for spec in specs {
            let scratch = self.dir(&task.task_id).join("scratch");
            let _ = fs::remove_dir_all(&scratch);
            private_dir(&scratch)?;
            context::export(&task.worktree, &scratch)?;
            let flag = self.cancel_flag(task);
            let stop = || flag.exists() || abort();
            let run = runner::run(self.paths, spec, &scratch, &tree, limit.unwrap_or(Duration::MAX), &stop);
            let _ = fs::remove_dir_all(&scratch);
            let run = match run {
                Ok(run) => run,
                Err(e) => {
                    task.reason = e.message.clone();
                    self.set(task, Status::Blocked)?;
                    return Err(e);
                }
            };
            self.log(
                &task.task_id,
                "test",
                json!({"id": run.test_id, "outcome": run.outcome, "ms": run.duration_ms, "tree": tree}),
            )?;
            let cancelled = run.outcome == Outcome::Cancelled && flag.exists();
            task.runs.push(run);
            if cancelled {
                self.finish_cancel(task)?;
                return Ok(());
            }
        }
        self.set(task, before)
    }

    /// Decide what the executor's own evidence means. The model's summary has no say.
    fn settle(&self, task: &mut Task) -> Res<()> {
        if task.status == Status::Paused || task.round == 0 {
            return Ok(());
        }
        let tree = self.tree(task)?;
        let latest = |id: &str| task.runs.iter().rev().find(|r| r.test_id == id && r.tree == tree);
        let results: Vec<Option<&TestRun>> = self.project.tests.iter().map(|t| latest(&t.id)).collect();
        let (status, reason) = if results.is_empty() {
            (Status::NeedsApproval, "không có test nào trong allowlist, cần bạn tự xem diff".to_string())
        } else if results.iter().all(|r| r.is_some_and(|r| r.outcome == Outcome::Passed)) {
            (Status::Done, "mọi test trong allowlist đều đạt trên diff cuối".to_string())
        } else if let Some(failed) = results.iter().flatten().find(|r| r.outcome != Outcome::Passed) {
            // The baseline failure is expected, and re-running an unchanged tree proves nothing new.
            let empty = sha256(b"");
            let previous =
                task.runs.iter().rev().find(|r| r.test_id == failed.test_id && r.tree != empty && r.tree != failed.tree);
            if previous.is_some_and(|r| r.fingerprint == failed.fingerprint) {
                (Status::Failed, format!("test {} lặp cùng một lỗi hai lần", failed.test_id))
            } else if task.round - task.round_base >= self.project.max_rounds {
                (Status::Failed, format!("test {} còn đỏ sau {} vòng", failed.test_id, task.round - task.round_base))
            } else {
                let next = if task.channel == Channel::Manual { Status::WaitingUser } else { Status::Running };
                (next, format!("test {} còn đỏ", failed.test_id))
            }
        } else {
            (Status::Running, "chưa chạy đủ test trên diff hiện tại".to_string())
        };
        task.reason = reason;
        self.set(task, status)
    }

    pub fn test(&self, task_id: Option<&str>, only: Option<&str>, session: Option<&str>) -> Res<Value> {
        let (_lock, mut task) = self.locked(task_id, session)?;
        if self.dir(&task.task_id).join("journal.json").exists() {
            return err("RECOVERY", "lần ghi trước chưa rõ kết quả. Chạy: ntl resume");
        }
        if self.project.tests.is_empty() {
            return err("CONFIG", "chưa có test trong allowlist. Chạy: ntl init --test 'id=lệnh'");
        }
        let from = task.runs.len();
        self.run_tests(&mut task, only, None, &never)?;
        let runs: Vec<Value> = task.runs[from..].iter().map(full).collect();
        Ok(json!({"task_id": task.task_id, "status": task.status, "tests": runs}))
    }

    pub fn cancel(&self, task_id: Option<&str>, session: Option<&str>) -> Res<Value> {
        let task = self.pick(task_id, session)?;
        self.same_session(&task, session)?;
        // The flag first: if another process holds the lock, its test runner sees the flag and stops. Whoever has the
        // lock next carries the cancellation out, so it holds even when this process does not live to see it.
        atomic_write(&self.cancel_flag(&task), b"", 0o600)?;
        let Ok(_lock) = self.lock_task(&task.task_id, CANCEL_WAIT) else {
            return Ok(json!({"task_id": task.task_id, "cancel": "requested"}));
        };
        let generation = task.generation;
        let mut task = self.load(&task.task_id)?;
        if !task.status.active() && task.token_sha256.is_none() {
            let _ = fs::remove_file(self.cancel_flag(&task));
            let done = task.status == Status::Paused && task.generation > generation;
            let what = if done { "done" } else { "not_running" };
            return Ok(json!({"task_id": task.task_id, "cancel": what, "status": task.status}));
        }
        self.finish_cancel(&mut task)?;
        Ok(json!({"task_id": task.task_id, "cancel": "done", "status": task.status}))
    }

    /// Bumping the generation and dropping the token isolates any reply still in flight. A finished task stays finished:
    /// what its patch and tests showed is not undone by cancelling the talk about it.
    fn finish_cancel(&self, task: &mut Task) -> Res<()> {
        task.generation += 1;
        task.token_sha256 = None;
        if !matches!(task.status, Status::Done | Status::Failed) {
            task.reason = "người dùng đã hủy".into();
            // Cleared by the first write, so a request that changed nothing leaves the work before it as it was.
            // By hand the user may want the same question again, with `ntl resume`.
            let rested = task.resting.filter(|s| task.channel == Channel::WebMcp && matches!(s, Status::Done | Status::Failed));
            task.status = rested.unwrap_or(Status::Paused);
        }
        self.save(task)?;
        let _ = fs::remove_file(self.cancel_flag(task));
        attach::clear(&self.dir(&task.task_id).join("attach"));
        evidence::revoke(self.paths, &task.task_id, "task đã bị hủy")?;
        self.log(&task.task_id, "cancelled", json!({"generation": task.generation}))
    }

    /// Never re-runs a write. It classifies an interrupted one by hash, then reopens the task.
    pub fn resume(&self, task_id: Option<&str>, rollback: bool, session: Option<&str>) -> Res<Value> {
        let (_lock, mut task) = self.locked(task_id, session)?;
        if let Some(other) = Self::rival(&self.tasks(), task.oc_session.as_deref(), task.web_mode(), &task.task_id) {
            return err("BUSY", format!("task {} đang hoạt động", other.task_id));
        }
        let recovery = self.recover(&mut task, rollback)?;
        if matches!(task.status, Status::Done | Status::Failed) {
            return Ok(json!({"task_id": task.task_id, "status": task.status, "recovery": recovery, "note": "task đã kết thúc"}));
        }
        task.deadline = now() + self.project.task_ttl_s;
        task.reason = String::new();
        self.run_tests(&mut task, None, None, &never)?;
        // An unanswered follow-up is still open even though the code already passes.
        if task.resting.is_none() {
            self.settle(&mut task)?;
        }
        if !matches!(task.status, Status::Done | Status::Failed | Status::NeedsApproval) {
            // The user may be in a new chat by now.
            self.issue_packet(&mut task, true)?;
        }
        self.log(&task.task_id, "resumed", json!({"recovery": recovery, "status": task.status}))?;
        let packet = (task.status == Status::WaitingUser).then(|| self.packet_path(&task));
        Ok(
            json!({"task_id": task.task_id, "status": task.status, "generation": task.generation, "recovery": recovery, "packet": packet}),
        )
    }

    fn recover(&self, task: &mut Task, rollback: bool) -> Res<&'static str> {
        let dir = self.dir(&task.task_id);
        let path = dir.join("journal.json");
        let Ok(bytes) = fs::read(&path) else { return Ok("clean") };
        let journal: Journal = serde_json::from_slice(&bytes)
            .map_err(|e| crate::util::NtlError { code: "STATE", message: format!("journal: {e}") })?;
        let root = Root::open(&task.worktree)?;
        let mut current = vec![];
        for f in &journal.files {
            let hash = match root.read(&f.path) {
                Ok((bytes, _)) => Some(sha256(&bytes)),
                Err(e) if e.code == "NOT_FOUND" => None,
                Err(e) => return Err(e),
            };
            if hash != f.old_sha256 && hash.as_ref() != Some(&f.new_sha256) {
                return err(
                    "CONFLICT",
                    format!("{}: nội dung không phải bản cũ cũng không phải bản mới, cần bạn xử lý tay", f.path),
                );
            }
            current.push(hash);
        }
        let is_new = |i: usize| current[i].as_ref() == Some(&journal.files[i].new_sha256);
        let count = (0..current.len()).filter(|&i| is_new(i)).count();
        if count == current.len() && !rollback {
            self.accept(task, &journal)?;
            return Ok("completed");
        }
        if count > 0 && !rollback {
            return err(
                "RECOVERY",
                format!("bản vá mới ghi {count}/{} tệp. Chạy: ntl resume --rollback để trả về bản cũ", current.len()),
            );
        }
        for (i, f) in journal.files.iter().enumerate().filter(|(i, _)| is_new(*i)) {
            match &f.old_sha256 {
                Some(_) => {
                    let old = fs::read(dir.join("backup").join(i.to_string())).map_err(io("backup"))?;
                    root.write(&f.path, Some(&f.new_sha256), &old, f.mode)?;
                }
                None => root.remove(&f.path, &f.new_sha256)?,
            }
        }
        let _ = fs::remove_file(path);
        let _ = fs::remove_dir_all(dir.join("backup"));
        Ok(if count > 0 { "rolled_back" } else { "not_applied" })
    }

    pub fn status(&self, task_id: Option<&str>, session: Option<&str>) -> Res<Value> {
        let task = self.pick(task_id, session)?;
        // Steps ntl itself saw. This is progress of the local executor, never a stream of the model's words.
        let run = evidence::of_task(self.paths, &task.task_id);
        let progress = run.map(|r| {
            json!({"kind": "local_progress", "state": r["state"], "reason": r["reason"], "steps": r["steps"],
            "origin": r["origin"], "next": r["next"]})
        });
        let calls = fs::metadata(self.calls_path(&task.task_id)).map_or(0, |m| m.len());
        let others: Vec<String> =
            self.tasks().into_iter().filter(|t| t.status.active() && t.task_id != task.task_id).map(|t| t.task_id).collect();
        Ok(json!({
            "other_active_tasks": others,
            "task_id": task.task_id, "status": task.status, "reason": task.reason, "channel": task.channel,
            "progress": progress, "model_stream": false,
            "generation": task.generation, "round": task.round - task.round_base, "max_rounds": self.project.max_rounds,
            "requested_mode": task.requested_mode, "confirmed_mode": task.confirmed_mode, "mode_source": task.mode_source,
            "worktree": task.worktree, "base_sha": task.base_sha, "expires_in_s": task.deadline.saturating_sub(now()),
            "interrupted_write": self.dir(&task.task_id).join("journal.json").exists(),
            "waiting_approval": task.proposals.iter().filter(|(_, p)| !p.approved && !p.applied).map(|(h, _)| h).collect::<Vec<_>>(),
            "plan": task.plan, "skill": task.skill, "session": task.oc_session,
            "packet": self.packet_path(&task), "tests": task.runs.iter().map(brief).collect::<Vec<_>>(),
            "mcp_token": task.token_sha256.as_ref().and(task.token_deadline).map(|end| {
                json!({"expires_in_s": end.min(task.deadline).saturating_sub(now()), "calls_left": TOKEN_CALLS.saturating_sub(calls)})
            }),
        }))
    }

    /// Files this task wrote, from its own receipts.
    fn touched(task: &Task) -> BTreeSet<&str> {
        let applied = task.receipts.values().filter(|r| r.result["applied"] == true);
        applied.flat_map(|r| r.result["files"].as_array().into_iter().flatten().filter_map(|f| f["path"].as_str())).collect()
    }

    /// Where this task's patch would meet someone else's change: another task that wrote the same file, or the user's own
    /// tree when the file is no longer as it was at the base commit. ntl never merges; the user decides.
    fn conflicts(&self, task: &Task, changed: &[&str]) -> Res<Vec<Value>> {
        let mut found = vec![];
        for other in self.tasks() {
            if other.task_id == task.task_id
                || matches!(other.status, Status::Failed | Status::Blocked)
                || !other.worktree.is_dir()
            {
                continue;
            }
            let touched = Self::touched(&other);
            let both = changed.iter().filter(|p| touched.contains(**p));
            found.extend(both.map(|p| json!({"path": p, "with": format!("task {}", other.task_id), "task_id": other.task_id})));
        }
        if changed.is_empty() {
            return Ok(found);
        }
        let main = &self.project.root;
        let mut git_changes =
            git(main, &["diff", "--no-ext-diff", "--no-renames", "--name-only", "-z", "--cached", "HEAD", "--"])?;
        git_changes
            .extend(git(main, &["diff", "--no-ext-diff", "--no-renames", "--name-only", "-z", &task.base_sha, "HEAD", "--"])?);
        let changed_in_git: BTreeSet<&[u8]> = git_changes.split(|b| *b == 0).collect();
        let read = |root: &Root, path: &str| match root.read(path) {
            Ok((bytes, mode)) => Ok(Some((bytes, mode & 0o100))),
            Err(e) if e.code == "NOT_FOUND" => Ok(None),
            Err(e) => Err(e),
        };
        let (main_root, worktree) = (Root::open(main)?, Root::open(&task.worktree)?);
        for path in changed {
            let entry = git(main, &["--literal-pathspecs", "ls-tree", "-z", &task.base_sha, "--", path])?;
            let base = if entry.starts_with(b"100644 blob ") || entry.starts_with(b"100755 blob ") {
                let mode = if entry.starts_with(b"100755") { 0o100 } else { 0 };
                Some((git(main, &["cat-file", "blob", &format!("{}:{path}", task.base_sha)])?, mode))
            } else {
                None
            };
            let mine = read(&worktree, path)?;
            let ours = |t: &Option<(Vec<u8>, u32)>| {
                t.as_ref().is_some_and(|(bytes, mode)| {
                    task.taken.get(*path) == Some(&sha256(bytes)) && mine.as_ref().is_some_and(|(_, wanted)| wanted == mode)
                })
            };
            // A symlink, staged edit, rename, or change in HEAD also conflicts even when working bytes match.
            if changed_in_git.contains(path.as_bytes())
                || (base.is_none() && !entry.is_empty())
                || !read(&main_root, path).is_ok_and(|t| t == base || (base.is_some() && t == mine) || ours(&t))
            {
                found.push(json!({"path": path, "with": MAIN_CHANGED}));
            }
        }
        Ok(found)
    }

    /// Every changed file is in the user's own tree just as the task left it.
    fn in_main_tree(&self, task: &Task, changed: &str) -> bool {
        let read = |dir: &Path, path: &str| Root::open(dir).and_then(|r| r.read(path)).map(|(bytes, _)| bytes);
        changed.lines().all(|path| match (read(&task.worktree, path), read(&self.project.root, path)) {
            (Ok(mine), Ok(theirs)) => mine == theirs,
            (Err(mine), Err(theirs)) => mine.code == "NOT_FOUND" && theirs.code == "NOT_FOUND",
            _ => false,
        })
    }

    /// Everything this task did is in the user's own tree, and that tree has moved on. More work belongs on top of it.
    pub fn behind(&self, task: &Task) -> bool {
        let head = git_text(&self.project.root, &["rev-parse", "HEAD"]).unwrap_or_default();
        let changed = git_text(&task.worktree, &["diff", "--name-only", &task.base_sha, "--"]);
        head != task.base_sha && changed.is_ok_and(|changed| self.in_main_tree(task, &changed))
    }

    /// The commit this task still works on, when the user's tree has moved past it and the task's patch is not in it yet.
    pub fn left_behind(&self, task: &Task) -> Option<String> {
        let head = git_text(&self.project.root, &["rev-parse", "HEAD"]).ok()?;
        (head != task.base_sha && !self.behind(task)).then(|| task.base_sha.chars().take(8).collect())
    }

    pub fn report(&self, task_id: Option<&str>, session: Option<&str>) -> Res<Value> {
        let task = self.pick(task_id, session)?;
        let diff = self.diff(&task)?;
        let path = self.dir(&task.task_id).join("final.patch");
        atomic_write(&path, diff.as_bytes(), 0o600)?;
        let changed = git_text(&task.worktree, &["diff", "--name-only", &task.base_sha, "--"])?;
        let empty = sha256(b"");
        let conflicts = self.conflicts(&task, &changed.lines().collect::<Vec<_>>())?;
        // By the evidence for this very diff, whatever later talk about it did to the task's status.
        let tree = sha256(diff.as_bytes());
        let latest = |id: &str| task.runs.iter().rev().find(|r| r.test_id == id && r.tree == tree);
        let tested = self.project.tests.iter().all(|t| latest(&t.id).is_some_and(|r| r.outcome == Outcome::Passed));
        let applied = !changed.is_empty() && self.in_main_tree(&task, &changed);
        let merge = (conflicts.is_empty() && !applied)
            .then(|| format!("git -C {} apply {}", self.project.root.display(), path.display()));
        Ok(json!({
            "beside": self.beside(&task), "worktree": task.worktree,
            "patch_in": if applied { "MAIN_TREE" } else { "WORKTREE" }, "merge_state": if conflicts.is_empty() { "CLEAN" } else { "CONFLICT" }, "conflicts": conflicts,
            "task_id": task.task_id, "status": task.status, "reason": task.reason, "channel": task.channel,
            "executor": "ntl (Rust), không phải tool native của OpenCode",
            "inference_api_calls_by_ntl": 0, "cost": "UNKNOWN", "cost_guard": guard::last_report(self.paths), "streaming": false,
            "turns": task.turns, "changed_lines": self.changed_lines(&task)?,
            "requested_mode": task.requested_mode, "confirmed_mode": task.confirmed_mode, "mode_source": task.mode_source,
            "rounds": task.round, "user_pastes": task.user_pastes, "changed_files": changed.lines().collect::<Vec<_>>(),
            "before": task.runs.iter().filter(|r| r.tree == empty).map(brief).collect::<Vec<_>>(),
            "after": task.runs.iter().filter(|r| r.tree != empty).map(brief).collect::<Vec<_>>(),
            "diff_sha256": sha256(diff.as_bytes()), "tested": tested, "can_take": merge.is_some() && tested && !changed.is_empty() && !task.status.active(),
            "diff": diff, "patch_file": path, "merge": merge,
        }))
    }

    /// HEAD, index and working tree separately: staged changes can cancel unstaged changes in a diff against HEAD.
    fn main_tree(&self, base: &str) -> Res<(String, bool)> {
        let root = &self.project.root;
        let head = git_text(root, &["rev-parse", "HEAD"])?;
        let edit = ["diff", "--binary", "--no-ext-diff", "--no-textconv", "--no-color", "--no-renames"];
        let working = git(root, &[&edit[..], &["--"]].concat())?;
        let staged = git(root, &[&edit[..], &["--cached", &head, "--"]].concat())?;
        let untracked = git(root, &["ls-files", "-z", "--others", "--exclude-standard", "--"])?;
        let clean = head == base && working.is_empty() && staged.is_empty() && untracked.is_empty();
        Ok((format!("{head} {} {} {}", sha256(&working), sha256(&staged), sha256(&untracked)), clean))
    }

    /// The tests passed on the commit the task started from. When the user's tree is no longer that, they run once more on a
    /// copy of it with the patch in place. Returns the tree they ran against.
    fn tested_together(&self, task: &Task, files: &[&str]) -> Res<String> {
        let (now, clean) = self.main_tree(&task.base_sha)?;
        if clean {
            return Ok(now);
        }
        let scratch = self.dir(&task.task_id).join("together");
        let result = self.project.tests.iter().try_for_each(|spec| {
            let _ = fs::remove_dir_all(&scratch);
            private_dir(&scratch)?;
            context::export(&self.project.root, &scratch)?;
            let (from, to) = (Root::open(&task.worktree)?, Root::open(&scratch)?);
            for path in files {
                let (new, mode) = from.read(path)?;
                let old = to.read(path).ok().map(|(bytes, _)| sha256(&bytes));
                to.write(path, old.as_deref(), &new, mode)?;
            }
            let run = runner::run(self.paths, spec, &scratch, &now, Duration::MAX, &never)?;
            self.log(
                &task.task_id,
                "tested_together",
                json!({"id": run.test_id, "outcome": run.outcome, "ms": run.duration_ms}),
            )?;
            if run.outcome == Outcome::Passed {
                return Ok(());
            }
            err(
                "CONFLICT",
                format!(
                    "chưa ghi gì. Bản vá đạt test trên commit gốc, nhưng test {} không đạt khi ghép với cây chính hiện tại:\n{}\n\
                     Vẫn muốn đưa vào: thêm --prefer",
                    run.test_id,
                    clip(&run.output, 2000)
                ),
            )
        });
        let _ = fs::remove_dir_all(&scratch);
        result.map(|()| now)
    }

    /// Puts a finished task's files into the user's own tree, on their word for exactly this diff. Every file there must
    /// still be what the task started from; one that is not stops all of them. Commits nothing.
    /// `prefer`: the user has seen that another task changed the same file, and wants this one.
    pub fn take(
        &self,
        task_id: Option<&str>,
        session: Option<&str>,
        seen: Option<&str>,
        prefer: bool,
        dry_run: bool,
    ) -> Res<Value> {
        self.promote(task_id, session, seen, prefer, dry_run, false)
    }

    pub fn take_automatically(&self, id: &str, session: &str, hash: &str) -> Res<Value> {
        self.promote(Some(id), Some(session), Some(hash), false, false, true)
    }

    fn promote(
        &self,
        task_id: Option<&str>,
        session: Option<&str>,
        seen: Option<&str>,
        prefer: bool,
        dry_run: bool,
        automatic: bool,
    ) -> Res<Value> {
        // Before any lock, because tests take their time. Only for a diff the user has agreed to and that could go in.
        let mut together = None;
        if !dry_run && !prefer {
            let task = self.pick(task_id, session)?;
            self.same_session(&task, session)?;
            let report = self.report(Some(&task.task_id), session)?;
            if report["can_take"] == true && seen == report["diff_sha256"].as_str() {
                let files =
                    report["changed_files"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>();
                together = Some(self.tested_together(&task, &files)?);
            }
        }
        let _project = self.lock_project()?;
        let (_lock, mut task) = self.locked(task_id, session)?;
        let main_before = if dry_run { None } else { Some(self.main_tree(&task.base_sha)?.0) };
        if together.as_ref().is_some_and(|tree| Some(tree) != main_before.as_ref()) {
            return err("CONFLICT", "cây chính vừa đổi trong lúc chạy test ghép. Chưa ghi gì, gõ lại lệnh");
        }
        let take_dir = self.dir(&task.task_id).join("take-backup");
        if patch::promotion_pending(&take_dir) {
            if dry_run {
                return err("RECOVERY", "lần đưa bản vá trước bị gián đoạn; chạy lại ntl take không có --dry-run để khôi phục");
            }
            patch::rollback_promotion(&Root::open(&self.project.root)?, &take_dir)?;
            return err("RECOVERY", "đã khôi phục cây chính trước lần đưa bản vá bị gián đoạn; xem lại ntl report rồi duyệt lại");
        }
        let report = self.report(Some(&task.task_id), session)?;
        let sha = report["diff_sha256"].as_str().unwrap_or("");
        let files: Vec<&str> = report["changed_files"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let answer = |taken: bool| json!({"task_id": task.task_id, "mode": task.requested_mode, "beside": report["beside"], "diff_sha256": sha, "files": files, "taken": taken, "dry_run": dry_run, "status": task.status, "diff": report["diff"]});
        if files.is_empty() {
            return err("STATE", "task này không đổi tệp nào");
        }
        if automatic {
            let mut current = Project::load_id(self.paths, &self.project.workspace_id)?;
            // Starting a task records its mode; that is not a change in permissions.
            current.last_mode = self.project.last_mode;
            if current != self.project
                || !current.share_acknowledged
                || !current.auto_approves(files.iter().copied())
                || current.tests.is_empty()
                || task.status != Status::Done
                || together.is_none()
                || !crate::settings::load(self.paths).hands_free
            {
                return err("POLICY", "không còn đủ điều kiện tự đưa bản vá vào cây chính");
            }
        }
        let rows = || report["conflicts"].as_array().into_iter().flatten();
        let already_in_main = report["patch_in"] == "MAIN_TREE";
        let blocking: Vec<&Value> = rows().filter(|c| c["with"] == MAIN_CHANGED || (!prefer && !already_in_main)).collect();
        if !blocking.is_empty() {
            let text = |v: &Value| v.as_str().unwrap_or("").to_string();
            let what: Vec<String> = blocking.iter().map(|c| format!("{} ({})", text(&c["path"]), text(&c["with"]))).collect();
            let choose = if blocking.iter().any(|c| c["with"] == MAIN_CHANGED) {
                ""
            } else {
                ". Đã xem cả hai và chọn bản này: thêm --prefer"
            };
            return err(
                "CONFLICT",
                format!("chưa ghi gì, các bản còn nguyên: {}. Xem diff bằng ntl report{choose}", what.join(", ")),
            );
        }
        if already_in_main {
            return Ok(answer(true));
        }
        if report["tested"] != true || task.status.active() {
            return err(
                "STATE",
                format!("task đang ở {:?}: {}. Chỉ đưa vào khi mọi test đã đạt trên diff cuối", task.status, task.reason),
            );
        }
        if dry_run {
            return Ok(answer(false));
        }
        if seen != Some(sha) {
            return err(
                "NEEDS_CONFIRM",
                format!("xem diff rồi đồng ý đúng bản đó: ntl take --task {} --sha {sha}", task.task_id),
            );
        }
        // Conflicts were ruled out by content. Here every file is read, then written, against the hash it was read with.
        let (from, to) = (Root::open(&task.worktree)?, Root::open(&self.project.root)?);
        let read = |root: &Root, path: &str| match root.read(path) {
            Ok(found) => Ok(Some(found)),
            Err(e) if e.code == "NOT_FOUND" => Ok(None),
            Err(e) => Err(e),
        };
        let excluded = context::ignored(&task.worktree, &[])?;
        let mut plan = Vec::with_capacity(files.len());
        for path in &files {
            policy::check_path(path)?;
            if let Some(why) = policy::write_protection(path, &self.project) {
                return err("PROTECTED", format!("{path}: {why}"));
            }
            if excluded.contains(*path) {
                return err("PROTECTED", format!("{path}: tệp bị Git bỏ qua"));
            }
            let Some((new, mode)) = read(&from, path)? else {
                return err("PATCH", format!("{path}: ntl không tự xóa tệp"));
            };
            let old = read(&to, path)?;
            let mode = old.as_ref().map_or(mode, |(_, mode)| *mode);
            plan.push(patch::Promotion { path, old, new, mode });
        }
        let done = answer(true);
        if self.tree(&task)? != sha || main_before != Some(self.main_tree(&task.base_sha)?.0) {
            return err("CONFLICT", "bản vá hoặc cây chính vừa đổi trong lúc duyệt; xem lại ntl report");
        }
        patch::promote(&to, &take_dir, &plan, || {
            self.log(&task.task_id, "taken", json!({"diff_sha256": sha, "files": files.len()}))?;
            task.taken.extend(plan.iter().map(|file| (file.path.to_string(), sha256(&file.new))));
            self.save(&task)
        })?;
        Ok(done)
    }

    pub fn approve(&self, hash: &str, session: Option<&str>) -> Res<Value> {
        // Two sessions may propose the very same change, and approving one says nothing about the other.
        let open = |t: &Task| t.proposals.get(hash).is_some_and(|p| !p.applied);
        let mine = |t: &Task| session.is_none_or(|s| t.oc_session.as_deref().is_none_or(|o| o == s));
        let all: Vec<Task> = self.tasks().into_iter().filter(|t| t.proposals.contains_key(hash)).collect();
        let id = match all.iter().filter(|t| open(t) && mine(t)).collect::<Vec<_>>()[..] {
            [one] => one.task_id.clone(),
            [] => match all.first() {
                Some(other) => other.task_id.clone(),
                None => return err("STATE", "không có đề xuất nào mang hash này"),
            },
            _ => return err("NEEDS_CONFIRM", "nhiều phiên cùng đề xuất bản vá này. Duyệt trong từng phiên bằng /ntl-approve"),
        };
        let (_lock, mut task) = self.locked(Some(&id), session)?;
        self.writable(&task, session, &[Status::NeedsApproval, Status::Running, Status::WaitingUser])?;
        task.proposals.get_mut(hash).expect("found above").approved = true;
        self.set(&mut task, Status::Running)?;
        self.log(&task.task_id, "approved", json!({"patch_sha256": hash}))?;
        evidence::approved(self.paths, &task.task_id, hash);
        Ok(json!({"task_id": task.task_id, "approved": hash}))
    }

    fn check_mcp_token(&self, task: &Task, token: &str) -> Res<()> {
        let end = task.token_deadline.map_or(task.deadline, |t| t.min(task.deadline));
        if token.split_once('.').is_none_or(|(id, secret)| {
            id != task.task_id || task.token_sha256.as_deref() != Some(sha256(secret.as_bytes()).as_str())
        }) || now() > end
            || self.cancel_flag(task).exists()
        {
            return err("UNAUTHORIZED", "task_token sai, đã hết hạn hoặc thuộc dự án khác");
        }
        Ok(())
    }

    /// Resolve an MCP caller and charge one call. The token is the only link between a ChatGPT conversation and a task.
    pub fn authorize(&self, token: &str) -> Res<Task> {
        let denied = || err("UNAUTHORIZED", "task_token sai, đã hết hạn hoặc thuộc dự án khác");
        let Some((id, _)) = token.split_once('.') else { return denied() };
        let Ok(task) = self.load(id) else { return denied() };
        self.check_mcp_token(&task, token)?;
        // One appended byte per call: atomic without the project lock, which a running test may hold.
        let path = self.calls_path(id);
        let mut calls = OpenOptions::new().create(true).append(true).mode(0o600).open(&path).map_err(io(path.display()))?;
        calls.write_all(b".").map_err(io(path.display()))?;
        if calls.metadata().map_err(io(path.display()))?.len() > TOKEN_CALLS {
            return err(
                "LIMIT",
                format!("token đã dùng hết {TOKEN_CALLS} lần gọi. Người dùng cần chạy ntl cancel rồi ntl resume"),
            );
        }
        Ok(task)
    }

    /// Every write a token holder makes passes here. A cancelled task has no token, so a paused task that
    /// still authenticates was only disconnected and may continue.
    fn mcp_gate(&self, task: &mut Task) -> Res<()> {
        self.writable(task, None, &[Status::WaitingUser, Status::Running, Status::NeedsApproval, Status::Paused])?;
        if task.status == Status::Paused
            && Self::rival(&self.tasks(), task.oc_session.as_deref(), task.web_mode(), &task.task_id).is_some()
        {
            return err("BUSY", "một task khác của phiên này đang hoạt động");
        }
        if matches!(task.status, Status::Paused | Status::WaitingUser) {
            task.status = Status::Running;
        }
        Ok(())
    }

    /// The MCP transport closed. Finished work is already recorded; only mark the pause.
    pub fn disconnected(&self, task_id: &str) -> Res<()> {
        let (_lock, mut task) = self.locked(Some(task_id), None)?;
        if task.channel == Channel::WebMcp && task.status == Status::Running {
            task.reason = "mất kết nối MCP, gọi lại tool hoặc chạy ntl resume".into();
            self.set(&mut task, Status::Paused)?;
            self.log(&task.task_id, "disconnected", json!({}))?;
        }
        Ok(())
    }

    /// The task a token names, locked. The token is checked again under the lock: it may have been withdrawn meanwhile.
    fn authorize_locked(&self, token: &str) -> Res<(File, Task)> {
        let id = self.authorize(token)?.task_id;
        let (lock, task) = self.locked(Some(&id), None)?;
        self.check_mcp_token(&task, token)?;
        Ok((lock, task))
    }

    /// What ChatGPT is about to do, shown in OpenCode while it works. Replaces the plan before it.
    pub fn set_plan(&self, token: &str, steps: Vec<String>) -> Res<Value> {
        let (_lock, mut task) = self.authorize_locked(token)?;
        let fits = |s: &String| !s.trim().is_empty() && s.len() <= 300 && !policy::has_hidden_chars(s) && !s.contains('\n');
        if steps.is_empty() || steps.len() > 8 || !steps.iter().all(fits) {
            return schema("kế hoạch cần 1 đến 8 bước, mỗi bước một dòng, tối đa 300 byte");
        }
        task.plan = steps.iter().map(|s| policy::redact(s)).collect();
        self.save(&task)?;
        self.log(&task.task_id, "planned", json!({"steps": task.plan.len()}))?;
        Ok(
            json!({"planned": task.plan.len(), "rounds_left": self.project.max_rounds.saturating_sub(task.round - task.round_base)}),
        )
    }

    pub fn propose(&self, token: &str, request_id: &str, changes: Vec<Change>, summary: String) -> Res<Value> {
        let (_lock, mut task) = self.authorize_locked(token)?;
        let patch_sha = sha256(&serde_json::to_vec(&changes).expect("serializable"));
        let key = format!("propose:{}", check_request_id(request_id)?);
        if let Some(done) = Self::receipt(&task, &key, &patch_sha)? {
            return Ok(done);
        }
        self.mcp_gate(&mut task)?;
        self.check_round(&task)?;
        let planned = patch::plan(&Root::open(&task.worktree)?, &self.project, &changes)?;
        let approved = self.project.auto_approves(planned.iter().map(|p| p.path.as_str()));
        let result = json!({
            "patch_sha256": patch_sha, "approved": approved, "changes": describe(&planned),
            "next": if approved { "call apply_approved_patch" } else { "wait: the user must approve this hash locally; poll task_status" },
        });
        task.proposals
            .insert(patch_sha.clone(), Proposal { changes, summary: policy::redact(&summary), approved, applied: false });
        task.receipts.insert(key, Receipt { content_sha256: patch_sha.clone(), result: result.clone() });
        self.log(&task.task_id, "proposed", json!({"patch_sha256": patch_sha, "approved": approved}))?;
        self.set(&mut task, if approved { Status::Running } else { Status::NeedsApproval })?;
        Ok(result)
    }

    pub fn apply_proposal(&self, token: &str, request_id: &str, patch_sha: &str) -> Res<Value> {
        let (_lock, mut task) = self.authorize_locked(token)?;
        let key = format!("apply:{}", check_request_id(request_id)?);
        if let Some(done) = Self::receipt(&task, &key, patch_sha)? {
            return Ok(done);
        }
        self.mcp_gate(&mut task)?;
        let Some(proposal) = task.proposals.get(patch_sha) else {
            return err("STATE", "không có đề xuất nào mang hash này");
        };
        if !proposal.approved {
            return err("UNAUTHORIZED", "đề xuất chưa được người dùng duyệt");
        }
        if proposal.applied {
            return err("STATE", "đề xuất đã được áp dụng bằng request_id khác");
        }
        let planned = patch::plan(&Root::open(&task.worktree)?, &self.project, &proposal.changes)?;
        self.commit(&mut task, &key, patch_sha, &planned)?;
        task.proposals.get_mut(patch_sha).expect("checked above").applied = true;
        let tree = self.tree(&task)?;
        task.receipts.get_mut(&key).expect("inserted by commit").result["tree"] = json!(tree);
        self.settle(&mut task)?;
        // Going round in circles: this very code was tested before. Taking everything back is no circle.
        let red = |r: &&TestRun| r.tree == tree && r.outcome != Outcome::Passed && tree != sha256(b"");
        if let Some(id) = task.runs.iter().find(red).map(|r| r.test_id.clone()) {
            task.reason = format!("bản vá đưa mã về đúng trạng thái đã thử, test {id} đã đỏ ở đó");
            self.set(&mut task, Status::Failed)?;
            return err("LIMIT", format!("{}. Dừng lại và báo người dùng", task.reason));
        }
        Ok(task.receipts[&key].result.clone())
    }

    /// `abort` is the client cancelling this one request, or going away. The task itself stays open.
    pub fn mcp_test(&self, token: &str, request_id: &str, test_id: &str, abort: &dyn Fn() -> bool) -> Res<Value> {
        let (_lock, mut task) = self.authorize_locked(token)?;
        let key = format!("test:{}", check_request_id(request_id)?);
        if let Some(done) = Self::receipt(&task, &key, &sha256(test_id.as_bytes()))? {
            return Ok(done);
        }
        self.mcp_gate(&mut task)?;
        // The tunnel drops any request older than 120 s, so answer before that.
        self.run_tests(&mut task, Some(test_id), Some(Duration::from_secs(100)), abort)?;
        let mut result = task.runs.last().map(full).unwrap_or_default();
        // Until a follow-up has changed something, green is where its work starts and must not lock the task.
        if task.resting.is_none() {
            self.settle(&mut task)?;
        }
        result["task_status"] = json!(task.status);
        result["reason"] = json!(task.reason);
        task.receipts.insert(key, Receipt { content_sha256: sha256(test_id.as_bytes()), result: result.clone() });
        self.save(&task)?;
        Ok(result)
    }

    /// Stop tracking a finished task: drops its worktree, keeps its report files.
    pub fn clean(&self) -> Res<Value> {
        let _project = self.lock_project()?;
        let mut removed = vec![];
        for task in self.tasks().iter().filter(|t| matches!(t.status, Status::Done | Status::Failed) && t.worktree.exists()) {
            // A follow-up may have reopened it a moment ago.
            let (_lock, task) = self.locked(Some(&task.task_id), None)?;
            if task.status.active() {
                continue;
            }
            self.report(Some(&task.task_id), None)?;
            git(&self.project.root, &["worktree", "remove", "--force", &task.worktree.to_string_lossy()])?;
            removed.push(task.task_id.clone());
        }
        Ok(json!({"removed_worktrees": removed}))
    }
}

/// A lock nobody releases by hand: it goes with the process that holds it, so none is ever stale.
fn lock_file(path: &Path, wait: Duration, busy: &str) -> Res<File> {
    let file = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path).map_err(io(path.display()))?;
    let end = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(_) if Instant::now() >= end => return err("BUSY", busy),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn left_out(selection: &Selection) -> Vec<Value> {
    selection.skipped.iter().map(|(path, why)| json!({"path": path, "reason": why})).collect()
}

fn listing(selection: &Selection) -> String {
    let line = |p: &Pick| {
        let lines: Vec<String> = p.lines.iter().map(|(a, b)| format!("{a}-{b}")).collect();
        let part = if lines.is_empty() { String::new() } else { format!(", chỉ dòng {}", lines.join(", ")) };
        format!("  {}  ({}{part})", p.path, p.reasons.join(", "))
    };
    selection.picks.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn check_request_id(id: &str) -> Res<&str> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        return schema("request_id chỉ gồm chữ, số, - _ . và tối đa 64 ký tự");
    }
    Ok(id)
}

fn describe(planned: &[Planned]) -> Vec<Value> {
    planned
        .iter()
        .map(|p| json!({"path": p.path, "created": p.old.is_none(), "new_sha256": sha256(&p.new), "bytes": p.new.len(), "warnings": p.warnings}))
        .collect()
}

fn brief(run: &TestRun) -> Value {
    json!({"id": run.test_id, "outcome": run.outcome, "exit_code": run.exit_code, "ms": run.duration_ms, "tree": run.tree, "at": run.at, "sandbox": run.limits})
}

fn full(run: &TestRun) -> Value {
    let mut value = brief(run);
    value["output"] = json!(run.output);
    value
}

/// Accepts bare JSON, or exactly one fenced block and nothing else that looks like one.
pub fn parse_response(bytes: &[u8]) -> Res<Response> {
    if bytes.len() > 1024 * 1024 {
        return err("LIMIT", "phản hồi lớn hơn 1 MiB");
    }
    let Ok(text) = std::str::from_utf8(bytes) else { return schema("phản hồi không phải UTF-8") };
    let text = text.trim().trim_start_matches('\u{feff}');
    let body = if text.starts_with('{') {
        text
    } else {
        let Some((_, rest)) = text.split_once("```json\n") else {
            return schema("không thấy khối ```json. Hãy bấm Copy ở khối mã của ChatGPT");
        };
        let Some((body, after)) = rest.rsplit_once("\n```") else { return schema("khối ```json chưa đóng") };
        if body.contains("\n```json\n") || after.contains("```") {
            return schema("có nhiều hơn một khối mã, cần đúng một khối ```json");
        }
        body
    };
    let response: Response = match serde_json::from_str(body) {
        Ok(r) => r,
        Err(e) => return schema(format!("JSON không đúng schema: {e}")),
    };
    if response.schema_version != 1 {
        return schema(format!("schema_version {} không được hỗ trợ, cần 1", response.schema_version));
    }
    if response.summary.len() > 4000 {
        return schema("summary quá 4000 byte");
    }
    Ok(response)
}
