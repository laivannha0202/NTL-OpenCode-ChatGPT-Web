//! Task state machine. A task is one request bound to one project, one base commit and one worktree.
use crate::config::{Paths, Project, WebMode, WritePolicy};
use crate::context;
use crate::patch::{self, Change, Planned, Root};
use crate::policy;
use crate::runner::{self, Outcome, TestRun};
use crate::util::{Res, atomic_write, err, git, git_text, io, now, private_dir, random_hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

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
    /// Occupies the project's single job slot.
    fn active(self) -> bool {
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

impl Store<'_> {
    pub fn dir(&self, task_id: &str) -> PathBuf {
        self.paths.state.join("tasks").join(task_id)
    }

    /// Held for the whole of any mutating operation, including the test run. Released by the kernel on crash.
    fn lock(&self) -> Res<File> {
        let path = self.paths.state.join("locks").join(&self.project.workspace_id);
        let file =
            OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(_) => err("BUSY", "một thao tác khác đang chạy trên dự án này"),
        }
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

    /// The named task, else the active one, else the most recent.
    pub fn pick(&self, task_id: Option<&str>) -> Res<Task> {
        if let Some(id) = task_id {
            return self.load(id);
        }
        let mut tasks = self.tasks();
        if tasks.is_empty() {
            return err("STATE", "dự án chưa có task nào. Chạy: ntl pack \"yêu cầu\"");
        }
        let at = tasks.iter().position(|t| t.status.active()).unwrap_or(0);
        Ok(tasks.swap_remove(at))
    }

    /// Append-only log: identifiers, hashes and outcomes only, never source text or requests.
    pub fn log(&self, task_id: &str, event: &str, detail: Value) -> Res<()> {
        let path = self.dir(task_id).join("events.jsonl");
        let mut file = OpenOptions::new().create(true).append(true).mode(0o600).open(&path).map_err(io(path.display()))?;
        writeln!(file, "{}", json!({"at": now(), "event": event, "detail": detail})).map_err(io(path.display()))
    }

    pub fn start(&mut self, options: StartOptions) -> Res<Value> {
        let _lock = self.lock()?;
        let request = options.request.trim();
        if request.is_empty() || request.len() > 16 * 1024 {
            return schema("yêu cầu rỗng hoặc dài hơn 16 KiB");
        }
        let tasks = self.tasks();
        if let Some((id, hash)) = &options.rpc_request
            && let Some(task) = tasks.iter().find(|t| t.rpc_request.as_ref().is_some_and(|(i, _)| i == id))
        {
            if task.rpc_request.as_ref().is_some_and(|(_, h)| h == hash) {
                return Ok(self.describe_start(task, true));
            }
            return err("ID_REUSE", "request_id đã dùng cho yêu cầu khác");
        }
        if let Some(task) = tasks.iter().find(|t| t.status.active()) {
            return err("BUSY", format!("task {} đang ở {:?}. Dùng ntl cancel hoặc hoàn tất trước", task.task_id, task.status));
        }
        if policy::has_secret(request) {
            return err("SECRET", "yêu cầu có vẻ chứa bí mật, đã chặn");
        }
        let root = &self.project.root;
        let Ok(base_sha) = git_text(root, &["rev-parse", "--verify", "HEAD^{commit}"]) else {
            return err("NO_GIT", "repo chưa có commit. Tạo bản thử: git add -A && git commit -m base");
        };
        let files = context::select(root, request, &options.files, options.channel)?;
        let mode = options.mode.or(self.project.last_mode).unwrap_or(WebMode::Think);
        if !options.confirmed && !self.project.share_acknowledged {
            let list = files.iter().map(|f| format!("  {f}")).collect::<Vec<_>>().join("\n");
            let scope = match options.channel {
                Channel::Manual => format!("Các tệp sẽ nằm trong gói gửi ChatGPT Web:\n{list}"),
                Channel::WebMcp => "ChatGPT Web sẽ được đọc mọi tệp tracked không nhạy cảm của dự án này.".to_string(),
            };
            return err("NEEDS_CONFIRM", format!("{scope}\nChưa có gì được gửi. Chạy lại với --yes để đồng ý."));
        }
        let dirty = !git(root, &["status", "--porcelain", "--untracked-files=no"])?.is_empty();
        let task_id = random_hex(8)?;
        let worktree = self.paths.state.join("worktrees").join(&task_id);
        private_dir(&self.dir(&task_id))?;
        let wt = worktree.to_string_lossy().into_owned();
        if let Err(e) = git(root, &["worktree", "add", "--quiet", "--detach", &wt, &base_sha]) {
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
        };
        atomic_write(&self.dir(&task.task_id).join("request.txt"), request.as_bytes(), 0o600)?;
        self.save(&task)?;
        self.log(&task.task_id, "created", json!({"base_sha": task.base_sha, "channel": task.channel, "requested_mode": mode}))?;
        self.project.share_acknowledged = true;
        self.project.last_mode = Some(mode);
        self.project.save(self.paths)?;
        let ready = (|| {
            if task.channel == Channel::Manual {
                self.run_tests(&mut task, None, None)?;
            }
            if task.status == Status::Paused {
                return Ok(());
            }
            self.set(&mut task, Status::ContextReady)?;
            self.issue_packet(&mut task)
        })();
        if let Err(e) = ready {
            // Do not leave a half-prepared task holding the project's only job slot.
            task.reason = e.message.clone();
            self.set(&mut task, Status::Blocked)?;
            return Err(e);
        }
        Ok(self.describe_start(&task, false))
    }

    fn set(&self, task: &mut Task, status: Status) -> Res<()> {
        task.status = status;
        self.save(task)
    }

    fn issue_packet(&self, task: &mut Task) -> Res<()> {
        let request = fs::read_to_string(self.dir(&task.task_id).join("request.txt")).map_err(io("request.txt"))?;
        let packet = match task.channel {
            Channel::Manual => context::packet(self, task, &request)?,
            Channel::WebMcp => {
                let secret = random_hex(24)?;
                task.token_sha256 = Some(sha256(secret.as_bytes()));
                context::mcp_prompt(self, task, &request, &format!("{}.{secret}", task.task_id))
            }
        };
        atomic_write(&self.packet_path(task), packet.as_bytes(), 0o600)?;
        self.log(
            &task.task_id,
            "packet",
            json!({"generation": task.generation, "bytes": packet.len(), "sha256": sha256(packet.as_bytes())}),
        )?;
        self.set(task, Status::WaitingUser)
    }

    pub fn packet_path(&self, task: &Task) -> PathBuf {
        self.dir(&task.task_id).join(format!("packet-{}.txt", task.generation))
    }

    fn describe_start(&self, task: &Task, replayed: bool) -> Value {
        json!({
            "task_id": task.task_id, "status": task.status, "channel": task.channel, "generation": task.generation,
            "base_sha": task.base_sha, "requested_mode": task.requested_mode, "confirmed_mode": task.confirmed_mode,
            "files": task.files, "packet": self.packet_path(task), "note": task.reason, "replayed": replayed,
            "baseline": task.runs.iter().map(brief).collect::<Vec<_>>(),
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
        let _lock = self.lock()?;
        let response = parse_response(bytes)?;
        let mut task = self.load(&response.task_id)?;
        self.same_session(&task, session)?;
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
        let planned = patch::plan(&Root::open(&task.worktree)?, &self.project, &response.changes)?;
        if dry_run {
            return Ok(
                json!({"dry_run": true, "task_id": task.task_id, "changes": describe(&planned), "summary": policy::redact(&response.summary)}),
            );
        }
        if let Some(mode) = attested {
            task.confirmed_mode = json!(mode).as_str().unwrap_or("unknown").into();
            task.mode_source = "user_attested".into();
        }
        task.user_pastes += 1;
        self.commit(&mut task, &key, &hash, &planned)?;
        self.finish_round(&mut task, &key)
    }

    fn check_round(&self, task: &Task) -> Res<()> {
        if task.round >= self.project.max_rounds {
            return err("LIMIT", format!("đã hết {} vòng sửa", self.project.max_rounds));
        }
        Ok(())
    }

    /// Journal, write, record. A crash at any point leaves either no journal or one that `resume` can classify.
    fn commit(&self, task: &mut Task, key: &str, hash: &str, planned: &[Planned]) -> Res<()> {
        self.check_round(task)?;
        let _ = fs::remove_file(self.cancel_flag(task));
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
        self.run_tests(task, None, None)?;
        self.settle(task)?;
        if task.status == Status::WaitingUser {
            self.issue_packet(task)?;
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

    pub fn tree(&self, task: &Task) -> Res<String> {
        Ok(sha256(&self.raw_diff(task)?))
    }

    fn raw_diff(&self, task: &Task) -> Res<Vec<u8>> {
        git(&task.worktree, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", &task.base_sha, "--"])
    }

    pub fn diff(&self, task: &Task) -> Res<String> {
        Ok(String::from_utf8_lossy(&self.raw_diff(task)?).into_owned())
    }

    /// Run one test, or every allowlisted test, on a disposable copy of the worktree.
    fn run_tests(&self, task: &mut Task, only: Option<&str>, limit: Option<Duration>) -> Res<()> {
        let specs = match only {
            Some(id) => vec![self.project.test(id)?],
            None => self.project.tests.iter().collect(),
        };
        let _ = fs::remove_file(self.cancel_flag(task));
        let before = task.status;
        self.set(task, Status::Testing)?;
        let tree = self.tree(task)?;
        for spec in specs {
            let scratch = self.dir(&task.task_id).join("scratch");
            let _ = fs::remove_dir_all(&scratch);
            private_dir(&scratch)?;
            context::export(&task.worktree, &scratch)?;
            let flag = self.cancel_flag(task);
            let run = runner::run(self.paths, spec, &scratch, &tree, limit.unwrap_or(Duration::MAX), &|| flag.exists());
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
            let cancelled = run.outcome == Outcome::Cancelled;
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
            } else if task.round >= self.project.max_rounds {
                (Status::Failed, format!("test {} còn đỏ sau {} vòng", failed.test_id, task.round))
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
        let _lock = self.lock()?;
        let mut task = self.pick(task_id)?;
        self.same_session(&task, session)?;
        if self.dir(&task.task_id).join("journal.json").exists() {
            return err("RECOVERY", "lần ghi trước chưa rõ kết quả. Chạy: ntl resume");
        }
        if self.project.tests.is_empty() {
            return err("CONFIG", "chưa có test trong allowlist. Chạy: ntl init --test 'id=lệnh'");
        }
        let from = task.runs.len();
        self.run_tests(&mut task, only, None)?;
        let runs: Vec<Value> = task.runs[from..].iter().map(full).collect();
        Ok(json!({"task_id": task.task_id, "status": task.status, "tests": runs}))
    }

    pub fn cancel(&self, task_id: Option<&str>, session: Option<&str>) -> Res<Value> {
        let task = self.pick(task_id)?;
        self.same_session(&task, session)?;
        // The flag first: if another process holds the lock, its test runner sees the flag and stops.
        atomic_write(&self.cancel_flag(&task), b"", 0o600)?;
        let Ok(_lock) = self.lock() else {
            return Ok(json!({"task_id": task.task_id, "cancel": "requested"}));
        };
        let mut task = self.load(&task.task_id)?;
        if !task.status.active() {
            let _ = fs::remove_file(self.cancel_flag(&task));
            return Ok(json!({"task_id": task.task_id, "cancel": "not_running", "status": task.status}));
        }
        self.finish_cancel(&mut task)?;
        Ok(json!({"task_id": task.task_id, "cancel": "done", "status": task.status}))
    }

    /// Bumping the generation and dropping the token isolates any reply still in flight.
    fn finish_cancel(&self, task: &mut Task) -> Res<()> {
        let _ = fs::remove_file(self.cancel_flag(task));
        task.generation += 1;
        task.token_sha256 = None;
        task.reason = "người dùng đã hủy".into();
        self.set(task, Status::Paused)?;
        self.log(&task.task_id, "cancelled", json!({"generation": task.generation}))
    }

    /// Never re-runs a write. It classifies an interrupted one by hash, then reopens the task.
    pub fn resume(&self, task_id: Option<&str>, rollback: bool, session: Option<&str>) -> Res<Value> {
        let _lock = self.lock()?;
        let mut task = self.pick(task_id)?;
        self.same_session(&task, session)?;
        if let Some(other) = self.tasks().iter().find(|t| t.status.active() && t.task_id != task.task_id) {
            return err("BUSY", format!("task {} đang hoạt động", other.task_id));
        }
        let recovery = self.recover(&mut task, rollback)?;
        if matches!(task.status, Status::Done | Status::Failed) {
            return Ok(json!({"task_id": task.task_id, "status": task.status, "recovery": recovery, "note": "task đã kết thúc"}));
        }
        task.deadline = now() + self.project.task_ttl_s;
        task.reason = String::new();
        self.run_tests(&mut task, None, None)?;
        self.settle(&mut task)?;
        if !matches!(task.status, Status::Done | Status::Failed | Status::NeedsApproval) {
            self.issue_packet(&mut task)?;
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

    pub fn status(&self, task_id: Option<&str>) -> Res<Value> {
        let task = self.pick(task_id)?;
        Ok(json!({
            "task_id": task.task_id, "status": task.status, "reason": task.reason, "channel": task.channel,
            "generation": task.generation, "round": task.round, "max_rounds": self.project.max_rounds,
            "requested_mode": task.requested_mode, "confirmed_mode": task.confirmed_mode, "mode_source": task.mode_source,
            "worktree": task.worktree, "base_sha": task.base_sha, "expires_in_s": task.deadline.saturating_sub(now()),
            "interrupted_write": self.dir(&task.task_id).join("journal.json").exists(),
            "waiting_approval": task.proposals.iter().filter(|(_, p)| !p.approved && !p.applied).map(|(h, _)| h).collect::<Vec<_>>(),
            "packet": self.packet_path(&task), "tests": task.runs.iter().map(brief).collect::<Vec<_>>(),
        }))
    }

    pub fn report(&self, task_id: Option<&str>) -> Res<Value> {
        let task = self.pick(task_id)?;
        let diff = self.diff(&task)?;
        let path = self.dir(&task.task_id).join("final.patch");
        atomic_write(&path, diff.as_bytes(), 0o600)?;
        let changed = git_text(&task.worktree, &["diff", "--name-only", &task.base_sha, "--"])?;
        let empty = sha256(b"");
        Ok(json!({
            "task_id": task.task_id, "status": task.status, "reason": task.reason, "channel": task.channel,
            "executor": "ntl (Rust), không phải tool native của OpenCode",
            "inference_api_calls_by_ntl": 0, "cost": "UNKNOWN",
            "requested_mode": task.requested_mode, "confirmed_mode": task.confirmed_mode, "mode_source": task.mode_source,
            "rounds": task.round, "user_pastes": task.user_pastes, "changed_files": changed.lines().collect::<Vec<_>>(),
            "before": task.runs.iter().filter(|r| r.tree == empty).map(brief).collect::<Vec<_>>(),
            "after": task.runs.iter().filter(|r| r.tree != empty).map(brief).collect::<Vec<_>>(),
            "diff": diff, "patch_file": path, "merge": format!("git -C {} apply {}", self.project.root.display(), path.display()),
        }))
    }

    pub fn approve(&self, hash: &str, session: Option<&str>) -> Res<Value> {
        let _lock = self.lock()?;
        let Some(mut task) = self.tasks().into_iter().find(|t| t.proposals.contains_key(hash)) else {
            return err("STATE", "không có đề xuất nào mang hash này");
        };
        self.writable(&task, session, &[Status::NeedsApproval, Status::Running, Status::WaitingUser])?;
        task.proposals.get_mut(hash).expect("found above").approved = true;
        self.set(&mut task, Status::Running)?;
        self.log(&task.task_id, "approved", json!({"patch_sha256": hash}))?;
        Ok(json!({"task_id": task.task_id, "approved": hash}))
    }

    /// Resolve an MCP caller. The token is the only thing that links a ChatGPT conversation to a task.
    pub fn authorize(&self, token: &str) -> Res<Task> {
        let denied = || err("UNAUTHORIZED", "task_token sai, đã hết hạn hoặc thuộc dự án khác");
        let Some((id, secret)) = token.split_once('.') else { return denied() };
        let Ok(task) = self.load(id) else { return denied() };
        if task.token_sha256.as_deref() != Some(sha256(secret.as_bytes()).as_str()) || now() > task.deadline {
            return denied();
        }
        Ok(task)
    }

    /// Every write a token holder makes passes here. A cancelled task has no token, so a paused task that
    /// still authenticates was only disconnected and may continue.
    fn mcp_gate(&self, task: &mut Task) -> Res<()> {
        self.writable(task, None, &[Status::WaitingUser, Status::Running, Status::NeedsApproval, Status::Paused])?;
        if task.status == Status::Paused && self.tasks().iter().any(|t| t.status.active()) {
            return err("BUSY", "một task khác của dự án đang hoạt động");
        }
        if matches!(task.status, Status::Paused | Status::WaitingUser) {
            task.status = Status::Running;
        }
        Ok(())
    }

    /// The MCP transport closed. Finished work is already recorded; only mark the pause.
    pub fn disconnected(&self) -> Res<()> {
        let _lock = self.lock()?;
        for mut task in self.tasks().into_iter().filter(|t| t.channel == Channel::WebMcp && t.status == Status::Running) {
            task.reason = "mất kết nối MCP, gọi lại tool hoặc chạy ntl resume".into();
            self.set(&mut task, Status::Paused)?;
            self.log(&task.task_id, "disconnected", json!({}))?;
        }
        Ok(())
    }

    pub fn propose(&self, token: &str, request_id: &str, changes: Vec<Change>, summary: String) -> Res<Value> {
        let _lock = self.lock()?;
        let mut task = self.authorize(token)?;
        let patch_sha = sha256(&serde_json::to_vec(&changes).expect("serializable"));
        let key = format!("propose:{}", check_request_id(request_id)?);
        if let Some(done) = Self::receipt(&task, &key, &patch_sha)? {
            return Ok(done);
        }
        self.mcp_gate(&mut task)?;
        self.check_round(&task)?;
        let planned = patch::plan(&Root::open(&task.worktree)?, &self.project, &changes)?;
        let approved = self.project.write_policy == WritePolicy::Auto;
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
        let _lock = self.lock()?;
        let mut task = self.authorize(token)?;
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
        self.settle(&mut task)?;
        Ok(task.receipts[&key].result.clone())
    }

    pub fn mcp_test(&self, token: &str, request_id: &str, test_id: &str) -> Res<Value> {
        let _lock = self.lock()?;
        let mut task = self.authorize(token)?;
        let key = format!("test:{}", check_request_id(request_id)?);
        if let Some(done) = Self::receipt(&task, &key, &sha256(test_id.as_bytes()))? {
            return Ok(done);
        }
        self.mcp_gate(&mut task)?;
        // The tunnel drops any request older than 120 s, so answer before that.
        self.run_tests(&mut task, Some(test_id), Some(Duration::from_secs(100)))?;
        let mut result = task.runs.last().map(full).unwrap_or_default();
        if task.status != Status::Paused {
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
        let _lock = self.lock()?;
        let mut removed = vec![];
        for task in self.tasks().iter().filter(|t| matches!(t.status, Status::Done | Status::Failed) && t.worktree.exists()) {
            self.report(Some(&task.task_id))?;
            git(&self.project.root, &["worktree", "remove", "--force", &task.worktree.to_string_lossy()])?;
            removed.push(task.task_id.clone());
        }
        Ok(json!({"removed_worktrees": removed}))
    }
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
