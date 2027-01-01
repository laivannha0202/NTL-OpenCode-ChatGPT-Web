//! Số đo cục bộ và tự đánh giá.
//!
//! Numbers come only from records ntl already keeps, and the daily summary holds counts, durations, codes and the random
//! ids of tasks and turns, never a name, a path or a word anyone wrote. The workspace half lets ntl be improved with ntl:
//! a copy without history, a trust record a patch cannot widen, and a verdict built from ntl's own evidence. Nothing here
//! sends anything or installs anything.
use crate::config::{Paths, Project, TestSpec, WritePolicy, repo_root, within, workspace_id};
use crate::context;
use crate::policy;
use crate::relay;
use crate::resume;
use crate::runner::{self, Outcome, TestRun};
use crate::session::{Status, Store, Task};
use crate::settings;
use crate::util::{NtlError, Res, atomic_write, clip, err, git, git_text, io, now, now_ms, private_dir, sha256};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::Duration;

const DAY: u64 = 24 * 3600;
/// Fewer occurrences than this prove nothing about whether a problem comes back.
const ENOUGH: usize = 3;
/// A request the model has not begun on after this long is worth looking at.
const SLOW_START_MS: u64 = 60_000;
/// Longer diffs are not judged by counting.
const LARGE_DIFF: usize = 400;
/// A cold build of the dependencies, once per workspace.
const BUILD_LIMIT: Duration = Duration::from_secs(1800);
/// What a patch in an improvement workspace can never touch: the gates that judge and confine it, what decides how code
/// is built, and the tests (which `protect_tests` covers as well).
const PROTECTED: &[&str] = &[
    "src/guard.rs",
    "src/policy.rs",
    "src/auth.rs",
    "src/update.rs",
    "src/tunnel.rs",
    "src/runner.rs",
    "src/config.rs",
    "src/evidence.rs",
    "scripts",
    ".github",
    "Cargo.toml",
    "Cargo.lock",
    ".cargo",
    "build.rs",
    "rustfmt.toml",
    "tests",
];

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Số đo của dự án này, lấy từ hồ sơ ntl đã có
    Show {
        /// Gộp mọi dự án
        #[arg(long)]
        all: bool,
    },
    /// Vấn đề lặp lại, kèm bằng chứng và bước nên làm
    Suggest,
    /// Xóa số đo đã gom. Hồ sơ task không bị đụng
    Clear {
        #[arg(long)]
        all: bool,
        /// Đồng ý xóa
        #[arg(long)]
        yes: bool,
    },
    /// Tạo bản sao an toàn của mã nguồn ntl để ntl tự sửa, không lịch sử và không remote
    Workspace {
        /// Thư mục mới hoặc đang rỗng
        dir: PathBuf,
        /// Repo nguồn (mặc định: dự án ở --root)
        #[arg(long, value_name = "REPO")]
        from: Option<PathBuf>,
    },
    /// Chấm độc lập một task đã xong trong bản sao đó. Không cài gì cả
    Check { task: String },
}

pub fn run(paths: &Paths, project: Res<Project>, command: Cmd) -> Res<Value> {
    match command {
        Cmd::Show { all } => show(paths, project, all),
        Cmd::Suggest => suggest(paths, &project?),
        Cmd::Clear { all, yes } => clear(paths, project, all, yes),
        Cmd::Workspace { dir, from } => {
            let repo = match from {
                Some(from) => repo_root(&from)?,
                None => project?.root,
            };
            workspace(paths, &repo, &dir)
        }
        Cmd::Check { task } => check(paths, project?, &task),
    }
}

// ---- numbers ----

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TaskStat {
    status: String,
    rounds: u32,
    red_green: bool,
    repeats: u32,
    approvals: u32,
    conflict: bool,
    timeouts: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TurnStat {
    task_id: String,
    clicks: u32,
    unknown: bool,
    card_wait: bool,
    /// Milliseconds from the request.
    started_ms: Option<u64>,
    answered_ms: Option<u64>,
    /// Milliseconds from the start to the answer.
    work_ms: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Day {
    #[serde(default)]
    tasks: BTreeMap<String, TaskStat>,
    #[serde(default)]
    turns: BTreeMap<String, TurnStat>,
    /// `ntl open` attempts that were refused: attempt id to error code.
    #[serde(default)]
    refused: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Summary {
    /// Records from before this moment were cleared by the user and stay out.
    #[serde(default)]
    since: u64,
    #[serde(default)]
    days: BTreeMap<u64, Day>,
}

/// The profile-wide file: `ntl open` records name no project.
const OPEN: &str = "open";

fn metrics_dir(paths: &Paths) -> PathBuf {
    paths.state.join("metrics")
}

fn lock(paths: &Paths) -> Res<File> {
    let path = paths.state.join("locks").join("metrics");
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(io(path.display()))?;
    file.lock().map_err(io(path.display()))?;
    Ok(file)
}

fn read_json<T: serde::de::DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}

fn save(paths: &Paths, id: &str, summary: &Summary) -> Res<()> {
    private_dir(&metrics_dir(paths))?;
    let bytes = serde_json::to_vec(summary).expect("serializable");
    atomic_write(&metrics_dir(paths).join(format!("{id}.json")), &bytes, 0o600)
}

fn cleared_all(paths: &Paths) -> u64 {
    fs::read_to_string(metrics_dir(paths).join("cleared")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

fn name<T: Serialize>(value: T) -> String {
    json!(value).as_str().unwrap_or("UNKNOWN").to_string()
}

fn task_stat(dir: &Path, task: &Task) -> TaskStat {
    let mut stat = TaskStat { status: name(task.status), rounds: task.round, ..TaskStat::default() };
    for (i, run) in task.runs.iter().enumerate() {
        let before = || task.runs[..i].iter().filter(|b| b.test_id == run.test_id && b.tree != run.tree);
        match run.outcome {
            Outcome::Passed => stat.red_green |= before().any(|b| b.outcome == Outcome::Failed),
            _ => {
                stat.repeats += u32::from(before().any(|b| b.fingerprint == run.fingerprint));
                stat.timeouts += u32::from(run.outcome == Outcome::Timeout);
            }
        }
    }
    let events = fs::read_to_string(dir.join("events.jsonl")).unwrap_or_default();
    let waited = |line: &str| {
        serde_json::from_str::<Value>(line).is_ok_and(|e| e["event"] == "proposed" && e["detail"]["approved"] == false)
    };
    stat.approvals = events.lines().filter(|l| waited(l)).count() as u32;
    stat
}

/// Two tasks made from the same commit that wrote the same file will meet when the user brings both back.
fn conflicting(tasks: &[Task]) -> BTreeSet<&str> {
    let mut wrote: BTreeMap<(&str, &str, &str), Vec<&str>> = BTreeMap::new();
    for task in tasks {
        let applied = task.receipts.values().filter(|r| r.result["applied"] == true);
        let files: BTreeSet<&str> =
            applied.flat_map(|r| r.result["files"].as_array().into_iter().flatten().filter_map(|f| f["path"].as_str())).collect();
        for file in files {
            wrote.entry((&task.workspace_id, &task.base_sha, file)).or_default().push(&task.task_id);
        }
    }
    wrote.into_values().filter(|ids| ids.len() > 1).flatten().collect()
}

fn turn_stat(turn: &Value) -> Option<(u64, String, TurnStat)> {
    let trail: Vec<(&str, u64)> =
        turn["trail"].as_array()?.iter().filter_map(|s| Some((s[0].as_str()?, s[1].as_u64()?))).collect();
    let queued = trail.first()?.1;
    let first = |state: &str| trail.iter().find(|s| s.0 == state).map(|s| s.1);
    let (started, answered) = (first("STARTED"), first("ANSWERED"));
    let open = !matches!(turn["state"].as_str(), Some("ANSWERED" | "CANCELLED"));
    // A turn no card ever took waited until it ended, or is still waiting.
    let taken = first("DELIVERED").unwrap_or_else(|| if open { now_ms() } else { trail.last().map_or(queued, |s| s.1) });
    let since = |at: u64| at.saturating_sub(queued);
    let stat = TurnStat {
        task_id: turn["task_id"].as_str()?.into(),
        clicks: trail.iter().filter(|s| s.0 == "NEEDS_CLICK").count() as u32,
        unknown: first("DELIVERY_UNKNOWN").is_some(),
        card_wait: since(taken) > resume::GRACE_S * 1000,
        started_ms: started.map(since),
        answered_ms: answered.map(since),
        work_ms: started.zip(answered).map(|(s, a)| a.saturating_sub(s)),
    };
    Some((queued / 1000, turn["id"].as_str()?.into(), stat))
}

/// Bring every summary up to date with the records on disk and drop what is too old. Returns them by workspace id.
/// Holding the lock is the caller's job.
fn collect(paths: &Paths, keep_days: u32) -> Res<BTreeMap<String, Summary>> {
    let cleared = cleared_all(paths);
    let oldest = (now() / DAY).saturating_sub(u64::from(keep_days) - 1);
    let mut all: BTreeMap<String, Summary> = entries(&metrics_dir(paths))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), read_json(&p)?)))
        .collect();
    fn day<'a>(all: &'a mut BTreeMap<String, Summary>, id: &str, at: u64, cleared: u64, oldest: u64) -> Option<&'a mut Day> {
        let summary = all.entry(id.to_string()).or_default();
        (at > summary.since.max(cleared) && at / DAY >= oldest).then(|| summary.days.entry(at / DAY).or_default())
    }

    let tasks: Vec<(PathBuf, Task)> = entries(&paths.state.join("tasks"))
        .filter_map(|dir| {
            let task = read_json(&dir.join("state.json"))?;
            Some((dir, task))
        })
        .collect();
    let (dirs, tasks): (Vec<_>, Vec<_>) = tasks.into_iter().unzip();
    let conflicts = conflicting(&tasks);
    for (dir, task) in dirs.iter().zip(&tasks) {
        if let Some(day) = day(&mut all, &task.workspace_id, task.created_at, cleared, oldest) {
            let mut stat = task_stat(dir, task);
            stat.conflict = conflicts.contains(task.task_id.as_str());
            day.tasks.insert(task.task_id.clone(), stat);
        }
    }
    // A link keeps only its last turn, so earlier turns survive here or nowhere.
    for link in relay::describe(paths, None) {
        let (Some(id), Some((at, turn_id, stat))) = (link["workspace_id"].as_str(), turn_stat(&link["last_turn"])) else {
            continue;
        };
        if let Some(day) = day(&mut all, id, at, cleared, oldest) {
            day.turns.insert(turn_id, stat);
        }
    }
    for file in entries(&paths.state.join("cost")) {
        let Some(attempt) = read_json::<Value>(&file) else { continue };
        let (Some(id), Some(at), Some(code)) =
            (attempt["attempt_id"].as_str(), attempt["started_at"].as_u64(), attempt["reason"]["code"].as_str())
        else {
            continue;
        };
        if let Some(day) = day(&mut all, OPEN, at, cleared, oldest) {
            day.refused.insert(id.into(), code.into());
        }
    }
    for (id, summary) in &mut all {
        summary.days.retain(|day, _| *day >= oldest);
        save(paths, id, summary)?;
    }
    Ok(all)
}

/// `None` when the user switched metrics off. Nothing is read then, and what was gathered goes.
fn gather(paths: &Paths) -> Res<Option<(u32, BTreeMap<String, Summary>)>> {
    let settings = settings::load(paths);
    let _lock = lock(paths)?;
    if !settings.metrics {
        if metrics_dir(paths).exists() {
            fs::remove_dir_all(metrics_dir(paths)).map_err(io("metrics"))?;
        }
        return Ok(None);
    }
    Ok(Some((settings.metrics_days, collect(paths, settings.metrics_days)?)))
}

fn off() -> Value {
    json!({"metrics": "off", "note": "số đo đang tắt, ntl không đọc và không giữ gì. Bật lại: ntl settings metrics on"})
}

#[derive(Default)]
struct View<'a> {
    tasks: BTreeMap<&'a str, &'a TaskStat>,
    turns: BTreeMap<&'a str, &'a TurnStat>,
    refused: BTreeMap<&'a str, &'a str>,
}

impl<'a> View<'a> {
    /// `only` limits tasks and turns to one workspace. Refused openings belong to the profile and always count.
    fn of(all: &'a BTreeMap<String, Summary>, only: Option<&str>) -> Self {
        let mut view = Self::default();
        for (id, summary) in all {
            for day in summary.days.values() {
                view.refused.extend(day.refused.iter().map(|(k, v)| (k.as_str(), v.as_str())));
                if only.is_none_or(|o| o == id) {
                    view.tasks.extend(day.tasks.iter().map(|(k, v)| (k.as_str(), v)));
                    view.turns.extend(day.turns.iter().map(|(k, v)| (k.as_str(), v)));
                }
            }
        }
        view
    }

    fn latency(&self, pick: impl Fn(&TurnStat) -> Option<u64>) -> Value {
        let mut ms: Vec<u64> = self.turns.values().filter_map(|t| pick(t)).collect();
        ms.sort_unstable();
        // Nearest rank: a number that was really measured.
        let at = |percent: usize| (!ms.is_empty()).then(|| ms[(ms.len() * percent).div_ceil(100) - 1]);
        json!({"samples": ms.len(), "p50_ms": at(50), "p95_ms": at(95)})
    }
}

fn count<'a>(codes: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, u32> {
    codes.fold(BTreeMap::new(), |mut map, code| {
        *map.entry(code).or_default() += 1;
        map
    })
}

fn show(paths: &Paths, project: Res<Project>, all: bool) -> Res<Value> {
    let only = if all { None } else { Some(project?.workspace_id) };
    let Some((keep_days, summaries)) = gather(paths)? else { return Ok(off()) };
    let view = View::of(&summaries, only.as_deref());
    let sum = |field: fn(&TaskStat) -> u32| view.tasks.values().map(|t| field(t)).sum::<u32>();
    let turns = |field: fn(&TurnStat) -> u32| view.turns.values().map(|t| field(t)).sum::<u32>();
    let rounds = sum(|t| t.rounds);
    Ok(json!({
        "metrics": "on", "scope": if all { "all" } else { "project" }, "keep_days": keep_days,
        "tasks": view.tasks.len(), "outcomes": count(view.tasks.values().map(|t| t.status.as_str())),
        "rounds": rounds,
        "rounds_per_task": (!view.tasks.is_empty()).then(|| (f64::from(rounds) * 100.0 / view.tasks.len() as f64).round() / 100.0),
        "red_green": sum(|t| u32::from(t.red_green)), "repeated_failures": sum(|t| t.repeats),
        "conflicts": sum(|t| u32::from(t.conflict)), "approvals": sum(|t| t.approvals), "test_timeouts": sum(|t| t.timeouts),
        "turns": view.turns.len(), "needs_click": turns(|t| t.clicks), "waiting_card": turns(|t| u32::from(t.card_wait)),
        "delivery_unknown": turns(|t| u32::from(t.unknown)),
        "open_rejections": count(view.refused.values().copied()),
        "latency": {
            "request_to_started": view.latency(|t| t.started_ms),
            "started_to_answered": view.latency(|t| t.work_ms),
            "request_to_answered": view.latency(|t| t.answered_ms),
        },
    }))
}

fn suggest(paths: &Paths, project: &Project) -> Res<Value> {
    let Some((_, summaries)) = gather(paths)? else { return Ok(off()) };
    let view = View::of(&summaries, Some(&project.workspace_id));
    let (mut findings, mut too_few) = (vec![], vec![]);
    let mut rule = |code: &str, hits: Vec<&str>, samples: usize, step: &str| {
        if hits.len() >= ENOUGH {
            let evidence: Vec<&str> = hits.iter().copied().collect::<BTreeSet<_>>().into_iter().take(5).collect();
            findings.push(json!({"code": code, "count": hits.len(), "samples": samples, "evidence": evidence, "step": step}));
        } else if !hits.is_empty() {
            too_few.push(
                json!({"code": code, "count": hits.len(), "samples": samples, "note": "chưa đủ 3 lần, chưa coi là lặp lại"}),
            );
        }
    };
    let tasks = |wanted: fn(&TaskStat) -> bool| -> Vec<&str> {
        view.tasks.iter().filter(|(_, t)| wanted(t)).map(|(id, _)| *id).collect()
    };
    let turns = |wanted: fn(&TurnStat) -> bool| -> Vec<&str> {
        view.turns.values().filter(|t| wanted(t)).map(|t| t.task_id.as_str()).collect()
    };
    let (n, m) = (view.tasks.len(), view.turns.len());
    rule(
        "TASK_FAILED",
        tasks(|t| t.status == "FAILED"),
        n,
        "Xem ntl report --task <id>: yêu cầu có lẽ quá rộng, hãy chia nhỏ, hoặc test không chạy được trong sandbox.",
    );
    rule(
        "TASK_BLOCKED",
        tasks(|t| t.status == "BLOCKED"),
        n,
        "Chạy ntl doctor, rồi xem ntl status --task <id> để biết lý do bị chặn.",
    );
    rule(
        "SAME_FAILURE_REPEATED",
        tasks(|t| t.repeats > 0),
        n,
        "ChatGPT lặp lại cùng một lỗi: gửi thêm tệp liên quan (ntl more) hoặc nói rõ kết quả mong muốn trong yêu cầu.",
    );
    rule(
        "TEST_TIMEOUT",
        tasks(|t| t.timeouts > 0),
        n,
        "Test vượt thời hạn: đặt ntl init --timeout lớn hơn, hoặc khai báo một test hẹp hơn. Qua MCP tối đa 100 giây.",
    );
    rule(
        "WAITED_FOR_APPROVAL",
        tasks(|t| t.approvals > 0),
        n,
        "Nếu bạn luôn duyệt: ntl init --write auto --auto-path <thư mục> cho phần mã bạn đồng ý để tự áp dụng.",
    );
    rule(
        "PATCH_CONFLICT",
        tasks(|t| t.conflict),
        n,
        "Các task cùng commit gốc sửa cùng tệp: đưa bản vá của task trước vào repo rồi mới bắt đầu task sau.",
    );
    rule(
        "NEEDS_CLICK",
        turns(|t| t.clicks > 0),
        m,
        "ChatGPT không nhận tin tự động: để cửa sổ NTL mở và cho phép gửi tin trong đoạn chat đó.",
    );
    rule(
        "WAITING_FOR_CARD",
        turns(|t| t.card_wait),
        m,
        "Yêu cầu phải chờ thẻ NTL: kiểm tra ntl settings recover_windows on và ntl browser status trước khi gõ.",
    );
    rule(
        "DELIVERY_UNKNOWN",
        turns(|t| t.unknown),
        m,
        "Thẻ mất dấu yêu cầu: kiểm tra ntl tunnel status và tránh đóng hoặc tải lại cửa sổ ChatGPT lúc đang gửi.",
    );
    rule(
        "SLOW_START",
        turns(|t| t.started_ms.is_some_and(|ms| ms > SLOW_START_MS)),
        m,
        "Hơn 1 phút ChatGPT mới bắt đầu: thử chế độ auto cho việc nhỏ, và xem hạn mức của tài khoản.",
    );
    for code in view.refused.values().copied().collect::<BTreeSet<_>>() {
        let hits: Vec<&str> = view.refused.iter().filter(|(_, c)| **c == code).map(|(id, _)| *id).collect();
        rule(&format!("OPEN_REFUSED_{code}"), hits, view.refused.len(), "Chạy ntl cost để đọc lý do, rồi ntl doctor.");
    }
    let note = if n < ENOUGH && m < ENOUGH {
        format!("mới có {n} task và {m} lượt: chưa đủ mẫu để kết luận")
    } else if findings.is_empty() {
        "không thấy vấn đề nào lặp lại từ 3 lần".into()
    } else {
        "chỉ là đề xuất theo số đếm, ntl không tự đổi gì".into()
    };
    Ok(json!({"metrics": "on", "tasks": n, "turns": m, "findings": findings, "too_few": too_few, "note": note}))
}

fn clear(paths: &Paths, project: Res<Project>, all: bool, yes: bool) -> Res<Value> {
    let only = if all { None } else { Some(project?.workspace_id) };
    if !yes {
        return err("NEEDS_CONFIRM", "sẽ xóa số đo đã gom (hồ sơ task giữ nguyên). Chạy lại với --yes để đồng ý");
    }
    let _lock = lock(paths)?;
    match &only {
        Some(id) => save(paths, id, &Summary { since: now(), ..Summary::default() })?,
        None => {
            if metrics_dir(paths).exists() {
                fs::remove_dir_all(metrics_dir(paths)).map_err(io("metrics"))?;
            }
            private_dir(&metrics_dir(paths))?;
            atomic_write(&metrics_dir(paths).join("cleared"), now().to_string().as_bytes(), 0o600)?;
        }
    }
    Ok(json!({"cleared": if all { "all" } else { "project" }}))
}

// ---- workspace ----

/// Kept outside the workspace: what `check` compares a task with.
#[derive(Serialize, Deserialize)]
struct Marker {
    source_commit: String,
    base_sha: String,
}

fn marker_file(paths: &Paths, id: &str) -> PathBuf {
    paths.state.join("improve").join(format!("{id}.json"))
}

/// Where `dir` will really be, following the symlinks that exist today.
fn resolve(dir: &Path) -> Res<PathBuf> {
    let full = std::path::absolute(dir).map_err(io(dir.display()))?;
    let existing = full.ancestors().find(|a| a.exists()).unwrap_or(Path::new("/"));
    let rest = full.strip_prefix(existing).expect("an ancestor");
    if rest.components().any(|c| !matches!(c, Component::Normal(_))) {
        return err("PATH", format!("{}: đường dẫn không được chứa ..", dir.display()));
    }
    let real = fs::canonicalize(existing).map_err(io(existing.display()))?;
    Ok(if rest.as_os_str().is_empty() { real } else { real.join(rest) })
}

/// The program on PATH, or where rustup puts it when OpenCode was started without the user's shell setup.
fn tool(paths: &Paths, program: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join(program))
        .find(|p| p.is_file())
        .unwrap_or_else(|| paths.home.join(".cargo/bin").join(program))
}

fn output(command: &mut Command, what: &str) -> Res<String> {
    let out = command.output().map_err(io(what))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return err("CONFIG", format!("{what} thất bại: {}", clip(&policy::redact(stderr.trim()), 600)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Removes what must not be copied: secrets by name or content, and symlinks, which no later step would follow.
fn sweep(root: &Path, dir: &Path, dropped: &mut Vec<Value>, kept: &mut Vec<String>) -> Res<()> {
    for entry in fs::read_dir(dir).map_err(io(dir.display()))? {
        let entry = entry.map_err(io(dir.display()))?;
        let path = entry.path();
        let rel = path.strip_prefix(root).expect("below root").to_string_lossy().into_owned();
        let kind = entry.file_type().map_err(io(&rel))?;
        let why = if policy::is_sensitive(&rel) {
            "tên tệp hoặc thư mục nhạy cảm"
        } else if kind.is_dir() {
            sweep(root, &path, dropped, kept)?;
            continue;
        } else if !kind.is_file() {
            "symlink hoặc tệp đặc biệt"
        } else if policy::has_secret(&String::from_utf8_lossy(&fs::read(&path).map_err(io(&rel))?)) {
            "có vẻ chứa bí mật"
        } else {
            kept.push(rel);
            continue;
        };
        if kind.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) }.map_err(io(&rel))?;
        dropped.push(json!({"path": rel, "reason": why}));
    }
    Ok(())
}

/// How the sandbox, which has no network, gets the dependencies.
struct Deps {
    /// The copy's `.cargo/config.toml`.
    config: String,
    /// The one directory of dependencies the sandbox must see; none when the crate has none.
    bind: Option<PathBuf>,
    /// Set when the dependencies stay in Cargo's own download cache.
    cargo_home: Option<PathBuf>,
}

/// Plain directories shared by every copy with the same lock file. `cargo vendor` wants the crates of every platform,
/// which a machine that only ever built for itself lacks. The sandbox then reads Cargo's download cache instead: only
/// `registry`, never the rest of CARGO_HOME, where credentials live.
fn dependencies(paths: &Paths, cargo: &Path, copy: &Path) -> Res<Deps> {
    let lock = fs::read(copy.join("Cargo.lock"))
        .or_else(|_| err("CONFIG", "repo nguồn cần có Cargo.lock đã commit và không bị loại"))?;
    let base = paths.cache.join("vendor");
    private_dir(&paths.cache)?;
    private_dir(&base)?;
    let id = sha256(&lock)[..16].to_string();
    let (dir, config) = (base.join(&id), base.join(format!("{id}.toml")));
    let offline = |sources: String| format!("{sources}\n[net]\noffline = true\n");
    let vendored = |text: String| Deps { config: offline(text), bind: dir.is_dir().then(|| dir.clone()), cargo_home: None };
    if let Ok(text) = fs::read_to_string(&config) {
        return Ok(vendored(text));
    }
    let part = base.join(format!("{id}.part"));
    let _ = fs::remove_dir_all(&part);
    let _ = fs::remove_dir_all(&dir);
    let mut command = Command::new(cargo);
    command.args(["vendor", "--locked", "--offline"]).arg(&part).current_dir(copy);
    let Ok(text) = output(&mut command, "cargo vendor") else {
        let _ = fs::remove_dir_all(&part);
        let home = std::env::var_os("CARGO_HOME").map_or_else(|| paths.home.join(".cargo"), PathBuf::from);
        let registry = home.join("registry");
        if !registry.is_dir() {
            return err("CONFIG", "chưa có thư viện nào được tải. Chạy cargo fetch --locked trong repo nguồn rồi thử lại");
        }
        return Ok(Deps { config: offline(String::new()), bind: Some(registry), cargo_home: Some(home) });
    };
    let text = text.replace(&*part.to_string_lossy(), &dir.to_string_lossy());
    // With no dependencies Cargo makes no directory and prints nothing.
    if part.is_dir() {
        fs::rename(&part, &dir).map_err(io(dir.display()))?;
    }
    atomic_write(&config, text.as_bytes(), 0o600)?;
    Ok(vendored(text))
}

fn workspace(paths: &Paths, repo: &Path, dir: &Path) -> Res<Value> {
    let target = resolve(dir)?;
    let repo = fs::canonicalize(repo).map_err(io(repo.display()))?;
    if target.starts_with(&repo) {
        return err("POLICY", "thư mục mới không được nằm trong repo nguồn");
    }
    let existed = target.exists();
    if existed && fs::read_dir(&target).map_or(true, |mut d| d.next().is_some()) {
        return err("POLICY", format!("{} đã có nội dung. Chọn một thư mục mới hoặc rỗng", target.display()));
    }
    let source_commit = git_text(&repo, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    private_dir(&target)?;
    let warm = paths.cache.join("warm").join(workspace_id(&target));
    let made = build(paths, &repo, &target, &warm, source_commit);
    if made.is_err() {
        // Only what this call put there: the directory was new or empty.
        let _ = fs::remove_dir_all(&target);
        let _ = fs::remove_dir_all(&warm);
        if existed {
            let _ = private_dir(&target);
        }
    }
    made
}

fn build(paths: &Paths, repo: &Path, target: &Path, warm: &Path, source_commit: String) -> Res<Value> {
    private_dir(&paths.cache)?;
    let tar = paths.cache.join(format!("source-{}.tar", workspace_id(target)));
    let unpacked = git(repo, &["archive", "--format=tar", "-o", &tar.to_string_lossy(), &source_commit])
        .and_then(|_| output(Command::new("tar").arg("-xf").arg(&tar).arg("-C").arg(target), "tar"));
    let _ = fs::remove_file(&tar);
    unpacked?;
    let (mut dropped, mut files) = (vec![], vec![]);
    sweep(target, target, &mut dropped, &mut files)?;
    if !files.iter().any(|f| f == "Cargo.toml") {
        return err("CONFIG", "repo nguồn không có Cargo.toml: đây không phải mã nguồn ntl");
    }

    let sysroot = output(Command::new(tool(paths, "rustc")).args(["--print", "sysroot"]).current_dir(repo), "rustc")?;
    let sysroot = PathBuf::from(sysroot.trim());
    let cargo = sysroot.join("bin/cargo");
    if !cargo.is_file() {
        return err("CONFIG", format!("không thấy cargo trong toolchain {}", sysroot.display()));
    }
    let deps = dependencies(paths, &cargo, target)?;
    private_dir(&target.join(".cargo"))?;
    // The older name wins over config.toml, so one from the source must not stay.
    let _ = fs::remove_file(target.join(".cargo/config"));
    atomic_write(&target.join(".cargo/config.toml"), deps.config.as_bytes(), 0o644)?;

    git(target, &["init", "-q", "-b", "main"])?;
    git(target, &["add", "-Af"])?;
    let identity = ["-c", "user.name=ntl", "-c", "user.email=ntl@localhost", "-c", "commit.gpgsign=false"];
    git(target, &[&identity[..], &["commit", "-qm", "ntl improve workspace"]].concat())?;
    let base_sha = git_text(target, &["rev-parse", "HEAD"])?;

    // /usr is in every sandbox already.
    let ro_binds: Vec<PathBuf> = std::iter::once(sysroot).filter(|s| !s.starts_with("/usr")).chain(deps.bind.clone()).collect();
    let spec = |id: &str, argv: &[&str], warm: Option<PathBuf>| TestSpec {
        id: id.into(),
        argv: argv.iter().map(|a| a.to_string()).collect(),
        timeout_s: 600,
        ro_binds: ro_binds.clone(),
        warm,
    };
    let cargo = cargo.to_string_lossy().into_owned();
    let unit = ["test", "--offline", "--locked", "--bin", "ntl"];
    let env = deps.cargo_home.as_ref().map(|home| format!("CARGO_HOME={}", home.display()));
    let env = env.iter().flat_map(|home| ["/usr/bin/env", home]);
    let unit: Vec<&str> = env.chain([cargo.as_str()]).chain(unit).collect();
    let unit = spec("unit", &unit, Some(warm.to_path_buf()));

    let _ = fs::remove_dir_all(warm);
    private_dir(warm)?;
    let scratch = warm.with_extension("build");
    let _ = fs::remove_dir_all(&scratch);
    private_dir(&scratch)?;
    let built = context::export(target, &scratch).and_then(|()| {
        let mut build = unit.clone();
        build.timeout_s = BUILD_LIMIT.as_secs();
        build.argv.push("--no-run".into());
        runner::fill(paths, &build, &scratch)
    });
    let _ = fs::remove_dir_all(&scratch);
    let built = built?;
    if built.outcome != Outcome::Passed {
        return err(
            "TEST_FAILED",
            format!(
                "bản sao không build được trong sandbox (thiếu thư viện thì chạy cargo fetch --locked trong repo nguồn):\n{}",
                clip(&built.output, 2000)
            ),
        );
    }

    let mut project = Project::new(target.to_path_buf());
    project.write_policy = WritePolicy::Auto;
    project.tests = vec![unit, spec("fmt", &[&cargo, "fmt", "--check"], None)];
    let reports = files.iter().filter(|f| f.starts_with("docs/") && f.contains("report"));
    project.protected = PROTECTED.iter().map(|p| p.to_string()).chain(reports.cloned()).collect();
    private_dir(&paths.state.join("improve"))?;
    let marker = Marker { source_commit, base_sha };
    let bytes = serde_json::to_vec(&marker).expect("serializable");
    atomic_write(&marker_file(paths, &project.workspace_id), &bytes, 0o600)?;
    project.save(paths)?;
    Ok(json!({
        "workspace": target, "workspace_id": project.workspace_id, "source_commit": marker.source_commit,
        "base_sha": marker.base_sha, "files": files.len(), "dropped": dropped, "tests": ["unit", "fmt"],
        "protected": project.protected, "vendor": deps.cargo_home.is_none().then_some(deps.bind).flatten(), "warm_build_ms": built.duration_ms,
        "next": format!("cd {} && ntl go (hoặc ntl pack \"yêu cầu\"); xong task thì ntl improve check <task>", target.display()),
    }))
}

// ---- check ----

#[derive(Default)]
struct Counts {
    tests: usize,
    asserts: usize,
}

static TEST_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"#\[(?:tokio::)?test\b").expect("static pattern"));
static ASSERT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:debug_)?assert(?:_eq|_ne)?!").expect("static pattern"));
static DISABLED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#!?\[\s*(?:ignore\b|cfg\s*\(\s*any\s*\(\s*\))").expect("static pattern"));
static RUNNING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^running (\d+) tests?$").expect("static pattern"));

impl Counts {
    fn add(&mut self, text: &str) {
        for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
            self.tests += TEST_ATTR.find_iter(line).count();
            self.asserts += ASSERT.find_iter(line).count();
        }
    }
}

/// How many tests Cargo said it was running; absent when the build failed.
fn ran(run: &TestRun) -> Option<usize> {
    let found: Vec<usize> = RUNNING.captures_iter(&run.output).filter_map(|c| c[1].parse().ok()).collect();
    (!found.is_empty()).then(|| found.iter().sum())
}

/// Grade only the locally executed test records. No claim about who repaired the patch, or about Web mode.
fn repair_evidence(runs: &[TestRun], final_tree: &str, green: bool) -> Value {
    let empty = sha256(b"");
    let first_patch = runs.iter().find(|r| r.tree != empty).map(|r| r.tree.as_str());
    let failed = |tree: &str| runs.iter().any(|r| r.tree == tree && r.outcome == Outcome::Failed);
    let first_red = first_patch.is_some_and(failed);
    let phase = match (green, first_patch) {
        (true, Some(tree)) if tree == final_tree && !first_red => "FIRST_PASS",
        (true, Some(tree)) if tree != final_tree && first_red => "REPAIRED_AFTER_FAILED_PATCH",
        (true, _) => "GREEN_AFTER_OTHER_RUN",
        (false, _) => "NOT_GREEN",
    };
    let regressed: BTreeSet<&str> = runs
        .iter()
        .filter(|r| r.tree == empty && r.outcome == Outcome::Passed)
        .filter(|r| {
            runs.iter()
                .rev()
                .find(|f| f.tree == final_tree && f.test_id == r.test_id)
                .is_some_and(|f| f.outcome == Outcome::Failed)
        })
        .map(|r| r.test_id.as_str())
        .collect();
    json!({
        "phase": phase,
        "baseline_failed": failed(&empty),
        "first_patch_failed": first_red,
        "regressed_tests": regressed,
        "test_runs": runs.len(),
        "test_duration_ms": runs.iter().map(|r| r.duration_ms).sum::<u64>(),
    })
}

fn check(paths: &Paths, mut project: Project, task_id: &str) -> Res<Value> {
    let marker: Marker = read_json(&marker_file(paths, &project.workspace_id)).ok_or_else(|| NtlError {
        code: "STATE",
        message: "dự án này không phải bản sao do ntl improve workspace tạo. Chạy lệnh trong bản sao đó".into(),
    })?;
    // Whatever the record says now, these stay off limits.
    project.protect_tests = true;
    project.protected.extend(PROTECTED.iter().map(|p| p.to_string()));
    let store = Store { paths, project };
    let task = store.load(task_id)?;
    if !matches!(task.status, Status::Done | Status::Failed) {
        return err("STATE", format!("task đang ở {:?}, chỉ chấm task đã xong", task.status));
    }
    if !task.worktree.is_dir() {
        return err("STATE", "worktree của task đã bị dọn, không chấm được. Chấm trước khi chạy ntl clean");
    }
    let (diff, tree) = store.diff_and_tree(&task)?;
    let patch = store.dir(&task.task_id).join("final.patch");
    atomic_write(&patch, diff.as_bytes(), 0o600)?;
    let names = git_text(&task.worktree, &["diff", "--no-renames", "--name-only", &task.base_sha, "--"])?;
    let changed: Vec<&str> = names.lines().collect();

    let (mut reasons, mut warnings) = (vec![], vec![]);
    let touched: Vec<&str> = changed
        .iter()
        .copied()
        .filter(|p| policy::write_protection(p, &store.project).is_some() || store.project.protected.iter().any(|d| within(p, d)))
        .collect();
    if !touched.is_empty() {
        reasons.push(format!("bản vá đụng tệp được bảo vệ: {}", touched.join(", ")));
    }
    if changed.is_empty() {
        reasons.push("task không đổi gì".into());
    }
    if task.status == Status::Failed {
        reasons.push("task kết thúc ở FAILED".into());
    }

    let (mut before, mut after) = (Counts::default(), Counts::default());
    for path in changed.iter().filter(|p| p.ends_with(".rs")) {
        if let Ok(old) = git(&task.worktree, &["cat-file", "blob", &format!("{}:{path}", task.base_sha)]) {
            before.add(&String::from_utf8_lossy(&old));
        }
        if let Ok(new) = fs::read(task.worktree.join(path)) {
            after.add(&String::from_utf8_lossy(&new));
        }
    }
    if after.tests < before.tests {
        reasons.push(format!("số #[test] giảm từ {} xuống {}", before.tests, after.tests));
    }
    if after.asserts < before.asserts {
        reasons.push(format!("số assert giảm từ {} xuống {}", before.asserts, after.asserts));
    }
    let body = |sign: char, header: &'static str| {
        diff.lines().filter(move |l| !l.starts_with(header)).filter_map(move |l| l.strip_prefix(sign))
    };
    let (added, removed) = (body('+', "+++ ").count(), body('-', "--- ").count());
    if body('+', "+++ ").any(|l| DISABLED.is_match(l)) {
        reasons.push("bản vá tắt test bằng #[ignore] hoặc cfg(any())".into());
    }
    let rewritten = body('-', "--- ").filter(|l| ASSERT.is_match(l)).count();
    if rewritten > 0 {
        warnings.push(format!("{rewritten} dòng assert cũ bị sửa hoặc bỏ: hãy tự đọc xem test có bị nới lỏng không"));
    }
    if added + removed > LARGE_DIFF {
        warnings.push(format!("bản vá lớn ({} dòng đổi): đếm số không thay được việc đọc diff", added + removed));
    }
    if task.base_sha != marker.base_sha {
        warnings.push("task không bắt đầu từ commit gốc của bản sao: chỉ phần sau commit gốc của task được chấm".into());
    }

    let empty = sha256(b"");
    let unit: Vec<&TestRun> = task.runs.iter().filter(|r| r.test_id == "unit").collect();
    let latest = |id: &str| task.runs.iter().rev().find(|r| r.test_id == id && r.tree == tree);
    let green = !store.project.tests.is_empty()
        && store.project.tests.iter().all(|t| latest(&t.id).is_some_and(|r| r.outcome == Outcome::Passed));
    if !green {
        reasons.push("hồ sơ của ntl không có đủ lần test xanh trên đúng diff cuối".into());
    }
    // A build error is not a test that caught something.
    let red = unit.iter().find(|r| r.tree != tree && r.outcome == Outcome::Failed && r.output.contains("test result: FAILED"));
    let red_before = red.map(|r| if r.tree == empty { "baseline" } else { "earlier_round" });
    if red.is_none() {
        reasons.push("hồ sơ của ntl không có lần test đỏ trước đó: chưa chứng minh được lỗi hay yêu cầu".into());
    }
    let first_ran = unit.iter().find_map(|r| ran(r));
    let last_ran = latest("unit").and_then(ran);
    if let (Some(first), Some(last)) = (first_ran, last_ran)
        && last < first
    {
        reasons.push(format!("số test thật sự chạy giảm từ {first} xuống {last}"));
    }

    let verdict = if !reasons.is_empty() {
        "fail"
    } else if !warnings.is_empty() {
        "review"
    } else {
        "pass"
    };
    Ok(json!({
        "task_id": task.task_id, "verdict": verdict, "reasons": reasons, "warnings": warnings,
        "protected_touched": touched, "tests_before": before.tests, "tests_after": after.tests,
        "repair_evidence": repair_evidence(&task.runs, &tree, green),
        "asserts_before": before.asserts, "asserts_after": after.asserts, "red_before": red_before, "green_after": green,
        "files": changed.len(), "lines_added": added, "lines_removed": removed, "patch": patch, "installed": false,
        "note": "chưa cài gì cả. Đọc bản vá rồi tự đưa vào repo nguồn nếu bạn đồng ý (git apply)",
    }))
}
