//! What one MCP prompt led to. Every prompt starts a run with its own nonce, and only calls that follow that nonce on
//! the same connection, in a causal order, count for it. Nothing is ever collected from another task or from a log.
//!
//! A run proves that some client drove the whole chain on this machine. It never proves who the client was: that part
//! is the user's own word, tied to the exact evidence they were shown, and it expires with the run.
use crate::config::Paths;
use crate::util::{Res, atomic_write, err, io, now, private_dir, random_hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub const RUN_TTL: u64 = 1800;
/// Small steps of the system clock are normal. Larger ones make every deadline here meaningless.
const SKEW: u64 = 5;
const MAX_READS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The bait repository of `ntl probe`.
    Verification,
    /// The user's own work.
    Product,
}

/// One `ntl mcp serve` process and the name its client gave itself.
pub struct Connection {
    pub id: String,
    pub mock: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Ping {
    at: u64,
    connection: String,
    client: String,
    mock: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Proposed {
    approved_by: Option<String>,
    /// The summary quotes the bait, so its author read the file.
    bait: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Applied {
    at: u64,
    patch_sha256: String,
    tree: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Attested {
    at: u64,
    expires_at: u64,
    evidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Revoked {
    at: u64,
    reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    schema_version: u32,
    pub run_id: String,
    kind: Kind,
    workspace_id: String,
    task_id: String,
    generation: u32,
    issued_at: u64,
    expires_at: u64,
    last_seen_at: u64,
    nonce_sha256: String,
    account_epoch: String,
    revoked: Option<Revoked>,
    ping: Option<Ping>,
    /// path -> sha256 as returned by `read_slice`
    reads: BTreeMap<String, String>,
    red_before: bool,
    proposals: BTreeMap<String, Proposed>,
    applied: Option<Applied>,
    /// Set only while they describe the tree in `applied`.
    tested_at: Option<u64>,
    diffed_at: Option<u64>,
    attested: Option<Attested>,
}

/// The part of a call's arguments that matters later; taken before the call consumes them.
#[derive(Default)]
pub struct Asked {
    changes: Vec<(String, Option<String>)>,
    summary: String,
    patch: String,
}

impl Asked {
    pub fn of(tool: &str, args: &Value) -> Self {
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        match tool {
            "propose_patch" => Self {
                changes: args["changes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| (text(&c["path"]), c["old_sha256"].as_str().map(str::to_string)))
                    .collect(),
                summary: text(&args["summary"]),
                patch: String::new(),
            },
            "apply_approved_patch" => Self { patch: text(&args["patch_sha256"]), ..Self::default() },
            _ => Self::default(),
        }
    }
}

impl Run {
    /// Why this run counts for nothing right now, if it does not.
    fn invalid(&self, epoch: &str, now: u64) -> Option<String> {
        if let Some(r) = &self.revoked {
            return Some(format!("đã thu hồi: {}", r.reason));
        }
        if self.issued_at > now + SKEW || self.last_seen_at > now + SKEW {
            return Some("đồng hồ máy đã lùi, không xác định được thời hạn".into());
        }
        if self.expires_at.checked_sub(self.issued_at).is_none_or(|ttl| ttl == 0 || ttl > RUN_TTL) {
            return Some("bản ghi có thời hạn không hợp lệ".into());
        }
        if now >= self.expires_at {
            return Some("đã hết hạn".into());
        }
        (self.account_epoch != epoch).then(|| "đăng nhập trong ntl đã đổi sau khi bắt đầu".into())
    }

    fn steps(&self) -> Vec<(&'static str, bool)> {
        let proposal = self.applied.as_ref().and_then(|a| self.proposals.get(&a.patch_sha256));
        let approved = match proposal {
            Some(p) => p.approved_by.is_some(),
            None => self.applied.is_none() && self.proposals.values().any(|p| p.approved_by.is_some()),
        };
        let mut steps = vec![("ping", self.ping.is_some()), ("tool_read", !self.reads.is_empty())];
        if self.kind == Kind::Verification {
            steps.push(("bait_returned", self.proposals.values().any(|p| p.bait)));
        }
        steps.extend([
            ("approved", approved),
            ("tool_write", proposal.is_some_and(|p| p.bait || self.kind == Kind::Product)),
            ("named_test", self.tested_at.is_some()),
            ("result_return", self.diffed_at.is_some()),
        ]);
        steps
    }

    fn complete(&self) -> bool {
        self.steps().iter().all(|(_, ok)| *ok)
    }

    fn mock(&self) -> bool {
        self.ping.as_ref().is_some_and(|p| p.mock)
    }

    /// Short name for exactly the evidence recorded so far.
    fn digest(&self) -> String {
        let all = json!([
            self.run_id,
            self.ping,
            self.reads,
            self.red_before,
            self.proposals,
            self.applied,
            self.tested_at,
            self.diffed_at
        ]);
        sha256(all.to_string().as_bytes())[..12].to_string()
    }

    fn attested(&self, now: u64) -> Option<&Attested> {
        self.attested.as_ref().filter(|a| {
            a.at <= now + SKEW && now < a.expires_at && a.expires_at <= self.expires_at && a.evidence == self.digest()
        })
    }

    fn reads_cover(&self, changes: &[(String, Option<String>)]) -> bool {
        !self.reads.is_empty()
            && changes.iter().all(|(path, old)| old.as_ref().is_none_or(|old| self.reads.get(path) == Some(old)))
    }

    /// Fold one answered call into the run. Returns whether anything changed.
    fn advance(&mut self, tool: &str, asked: &Asked, result: &Value, bait: Option<&str>, now: u64) -> bool {
        let text = |key: &str| result[key].as_str().unwrap_or("");
        match tool {
            "read_slice" if self.reads.len() < MAX_READS => {
                let hash = text("sha256").to_string();
                self.reads.insert(text("path").to_string(), hash.clone()) != Some(hash)
            }
            "propose_patch" if self.reads_cover(&asked.changes) => {
                let proposal = Proposed {
                    approved_by: (result["approved"] == true).then(|| "policy".into()),
                    bait: bait.is_some_and(|b| self.reads.contains_key("bait.txt") && asked.summary.contains(b)),
                };
                self.proposals.insert(text("patch_sha256").to_string(), proposal);
                true
            }
            "apply_approved_patch" => {
                (self.tested_at, self.diffed_at) = (None, None);
                let known = self.proposals.get(&asked.patch).is_some_and(|p| p.approved_by.is_some());
                self.applied =
                    known.then(|| Applied { at: now, patch_sha256: asked.patch.clone(), tree: text("tree").to_string() });
                true
            }
            "run_named_test" => {
                let on_patch = self.applied.as_ref().is_some_and(|a| a.tree == text("tree"));
                if on_patch && result["outcome"] == "passed" && result["task_status"] == "DONE" {
                    self.tested_at = Some(now);
                    return true;
                }
                let red = self.applied.is_none() && result["outcome"] == "failed";
                let changed = red && !self.red_before;
                self.red_before |= red;
                changed
            }
            "git_diff" => {
                let same = self.applied.as_ref().is_some_and(|a| a.tree == text("sha256"));
                if same && self.tested_at.is_some() && self.diffed_at.is_none() {
                    self.diffed_at = Some(now);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn view(&self, epoch: &str, now: u64) -> Value {
        let invalid = self.invalid(epoch, now);
        let (complete, attested) = (self.complete(), self.attested(now).is_some());
        let state = match (&invalid, complete, attested) {
            (Some(_), ..) => "INVALID",
            (None, true, true) => "ATTESTED",
            (None, true, false) => "COMPLETE",
            _ => "IN_PROGRESS",
        };
        let missing: Vec<&str> = self.steps().into_iter().filter(|(_, ok)| !ok).map(|(id, _)| id).collect();
        let next = match state {
            "INVALID" => "bắt đầu lại: ntl probe start, hoặc ntl cancel rồi ntl resume cho task của bạn".to_string(),
            "ATTESTED" => "không cần làm gì cho đến khi hết hạn".into(),
            _ if self.ping.is_none() => "dán prompt MCP vào ChatGPT, bước đầu tiên của nó là gọi ping".into(),
            "IN_PROGRESS" => format!("còn thiếu: {}", missing.join(", ")),
            _ => format!(
                "nếu chính bạn thấy ChatGPT Free thực hiện các lần gọi này: ntl doctor --live --attest-free {}.{}",
                self.run_id,
                self.digest()
            ),
        };
        json!({
            "run_id": self.run_id, "kind": self.kind, "workspace_id": self.workspace_id, "task_id": self.task_id,
            "generation": self.generation, "state": state, "reason": invalid, "missing": missing, "next": next,
            "source": if attested { "user_observed" } else { "none" },
            "origin": match &self.ping { None => "none", Some(p) if p.mock => "mock", Some(_) => "unverified" },
            "client_self_declared": self.ping.as_ref().map(|p| &p.client),
            "issued_at": self.issued_at, "verified_at": self.diffed_at.filter(|_| complete), "expires_at": self.expires_at,
            "red_before": self.red_before, "evidence": self.digest(),
            "steps": self.steps().iter().map(|(id, ok)| json!({"id": id, "result": if *ok { "PASS" } else { "UNKNOWN" }})).collect::<Vec<_>>(),
            // Handing a result to the transport is the last thing ntl can see.
            "tool_result_returned": self.diffed_at.is_some(), "chatgpt_received": "UNKNOWN", "opencode_received": "UNKNOWN",
        })
    }
}

fn task_dir(paths: &Paths, task_id: &str) -> PathBuf {
    paths.state.join("tasks").join(task_id)
}

pub fn epoch(paths: &Paths) -> String {
    fs::read_to_string(paths.state.join("account-epoch")).unwrap_or_default()
}

/// Signing in or out through ntl ends every open run.
pub fn account_changed(paths: &Paths) -> Res<()> {
    atomic_write(&paths.state.join("account-epoch"), random_hex(8)?.as_bytes(), 0o600)
}

fn load(dir: &Path) -> Option<Run> {
    let run: Run = serde_json::from_slice(&fs::read(dir.join("run.json")).ok()?).ok()?;
    (run.schema_version == 1).then_some(run)
}

fn save(dir: &Path, run: &Run) -> Res<()> {
    atomic_write(&dir.join("run.json"), &serde_json::to_vec_pretty(run).expect("serializable"), 0o600)
}

/// Read, decide and write under one lock, so two processes can neither lose an update nor both use a nonce.
/// Separate from the project lock, which a running test holds for minutes.
fn update<T>(dir: &Path, change: impl FnOnce(&mut Run, u64) -> (bool, T)) -> Res<Option<T>> {
    let path = dir.join("run.lock");
    let lock = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    lock.lock().map_err(io(path.display()))?;
    let Some(mut run) = load(dir) else { return Ok(None) };
    let now = now();
    let (changed, out) = change(&mut run, now);
    if changed {
        run.last_seen_at = run.last_seen_at.max(now);
        save(dir, &run)?;
    }
    Ok(Some(out))
}

/// Start the run of a freshly written MCP prompt and return its nonce. Any earlier run of the task ends here.
pub fn issue(paths: &Paths, workspace_id: &str, task_id: &str, generation: u32, kind: Kind) -> Res<String> {
    let nonce = format!("ntl-{}", random_hex(12)?);
    let hash = sha256(nonce.as_bytes());
    let at = now();
    let run = Run {
        schema_version: 1,
        run_id: random_hex(6)?,
        kind,
        workspace_id: workspace_id.into(),
        task_id: task_id.into(),
        generation,
        issued_at: at,
        expires_at: at + RUN_TTL,
        last_seen_at: at,
        nonce_sha256: hash.clone(),
        account_epoch: epoch(paths),
        revoked: None,
        ping: None,
        reads: BTreeMap::new(),
        red_before: false,
        proposals: BTreeMap::new(),
        applied: None,
        tested_at: None,
        diffed_at: None,
        attested: None,
    };
    let dir = task_dir(paths, task_id);
    let index = paths.state.join("nonces");
    private_dir(&index)?;
    // The lock file of a first run does not exist yet; `update` creates it and finds nothing to change.
    let old = update(&dir, |old, _| {
        let hash = old.nonce_sha256.clone();
        *old = run.clone();
        (true, hash)
    })?;
    match old {
        Some(hash) => drop(fs::remove_file(index.join(hash))),
        None => save(&dir, &run)?,
    }
    atomic_write(&index.join(hash), task_id.as_bytes(), 0o600)?;
    Ok(nonce)
}

/// A nonce counts once, before its deadline, on a server of the workspace it was issued for (`None`: a server for every
/// relay). Any other text is still echoed by the tool, and proves nothing.
pub fn ping(paths: &Paths, workspace_id: Option<&str>, nonce: &str, client: &str, connection: &Connection) -> Res<()> {
    let hash = sha256(nonce.as_bytes());
    let index = paths.state.join("nonces").join(&hash);
    let Ok(task_id) = fs::read_to_string(&index) else { return Ok(()) };
    let epoch = epoch(paths);
    let used = update(&task_dir(paths, &task_id), |run, now| {
        let ok = run.nonce_sha256 == hash
            && workspace_id.map_or_else(|| crate::relay::serves(paths, &run.workspace_id), |w| run.workspace_id == w)
            && run.ping.is_none()
            && run.invalid(&epoch, now).is_none();
        if ok {
            run.ping = Some(Ping { at: now, connection: connection.id.clone(), client: client.into(), mock: connection.mock });
        }
        (ok, ok)
    });
    if used.is_ok_and(|used| used == Some(true)) {
        let _ = fs::remove_file(index);
    }
    Ok(())
}

/// Record a call that succeeded and whose caller still waits for the answer.
pub fn record(paths: &Paths, task_id: &str, connection: &Connection, client: &str, tool: &str, asked: &Asked, result: &Value) {
    // A replayed receipt repeats an earlier answer; it is not a second event.
    if result["replayed"] == true {
        return;
    }
    let epoch = epoch(paths);
    // Losing this note only means less evidence, so it never fails the user's call.
    let _ = update(&task_dir(paths, task_id), |run, now| {
        let Some(ping) = run.ping.as_ref().filter(|_| run.invalid(&epoch, now).is_none()) else { return (false, ()) };
        if ping.connection != connection.id || ping.client != client {
            run.revoked = Some(Revoked { at: now, reason: "một kết nối khác đã tiếp tục task".into() });
            return (true, ());
        }
        let bait = match run.kind {
            Kind::Verification => fs::read_to_string(crate::probe::root(paths).join("bait.txt")).ok(),
            Kind::Product => None,
        };
        (run.advance(tool, asked, result, bait.as_deref().map(str::trim), now), ())
    });
}

/// The user approved a proposal on this machine.
pub fn approved(paths: &Paths, task_id: &str, patch: &str) {
    let _ = update(&task_dir(paths, task_id), |run, _| match run.proposals.get_mut(patch) {
        Some(p) if p.approved_by.is_none() => {
            p.approved_by = Some("user".into());
            (true, ())
        }
        _ => (false, ()),
    });
}

pub fn revoke(paths: &Paths, task_id: &str, reason: &str) -> Res<bool> {
    let dir = task_dir(paths, task_id);
    if !dir.join("run.json").exists() {
        return Ok(false);
    }
    let done = update(&dir, |run, now| {
        let open = run.revoked.is_none();
        if open {
            run.revoked = Some(Revoked { at: now, reason: reason.into() });
        }
        (open, open)
    })?;
    Ok(done == Some(true))
}

/// Runs of one workspace, newest first. Reads one small file per task and no logs.
fn runs(paths: &Paths, workspace_id: &str) -> Vec<Run> {
    let entries = fs::read_dir(paths.state.join("tasks")).into_iter().flatten().flatten();
    let mut runs: Vec<Run> = entries.filter_map(|e| load(&e.path())).filter(|r| r.workspace_id == workspace_id).collect();
    runs.sort_by(|a, b| (b.issued_at, &b.run_id).cmp(&(a.issued_at, &a.run_id)));
    runs
}

pub fn of_task(paths: &Paths, task_id: &str) -> Option<Value> {
    Some(load(&task_dir(paths, task_id))?.view(&epoch(paths), now()))
}

/// The one run that can say something about this workspace now. With several open, the user has to name one.
pub fn select(paths: &Paths, workspace_id: &str, run_id: Option<&str>) -> Res<Option<Value>> {
    let (all, epoch, now) = (runs(paths, workspace_id), epoch(paths), now());
    if let Some(id) = run_id {
        return match all.iter().find(|r| r.run_id == id) {
            Some(run) => Ok(Some(run.view(&epoch, now))),
            None => err("STATE", format!("dự án này không có lượt xác minh {id}")),
        };
    }
    let open: Vec<&Run> = all.iter().filter(|r| r.invalid(&epoch, now).is_none()).collect();
    match open[..] {
        [] => Ok(all.first().map(|r| r.view(&epoch, now))),
        [one] => Ok(Some(one.view(&epoch, now))),
        _ => {
            let ids: Vec<&str> = open.iter().map(|r| r.run_id.as_str()).collect();
            err("NEEDS_CONFIRM", format!("có nhiều lượt xác minh đang mở, chọn một bằng --run: {}", ids.join(", ")))
        }
    }
}

fn success_path(paths: &Paths, workspace_id: &str) -> PathBuf {
    paths.state.join("verified").join(format!("{workspace_id}.json"))
}

/// History only. It never raises the current state.
pub fn last_success(paths: &Paths, workspace_id: &str) -> Option<Value> {
    serde_json::from_slice(&fs::read(success_path(paths, workspace_id)).ok()?).ok()
}

/// `proof` is `<run>.<evidence>` as `ntl doctor --live` printed it, so the user vouches for what they were shown.
pub fn attest(paths: &Paths, workspace_id: &str, proof: &str) -> Res<String> {
    let Some((id, digest)) = proof.split_once('.') else {
        return err("NEEDS_CONFIRM", "--attest-free cần mã <lượt>.<bằng chứng> do ntl doctor --live in ra");
    };
    let Some(run) = runs(paths, workspace_id).into_iter().find(|r| r.run_id == id) else {
        return err("STATE", format!("dự án này không có lượt xác minh {id}"));
    };
    let epoch = epoch(paths);
    let done = update(&task_dir(paths, &run.task_id), |run, now| {
        let refusal = if run.run_id != id {
            Some(("STATE", "lượt xác minh vừa được thay bằng lượt mới".to_string()))
        } else if let Some(why) = run.invalid(&epoch, now) {
            Some(("EXPIRED", format!("lượt xác minh {why}")))
        } else if !run.complete() {
            Some(("STATE", "lượt xác minh chưa đủ các bước nên chưa có gì để xác nhận".into()))
        } else if run.digest() != digest {
            Some(("STALE", "bằng chứng đã đổi sau khi bạn xem. Chạy lại: ntl doctor --live".into()))
        } else {
            None
        };
        if let Some((code, message)) = refusal {
            return (false, err(code, message));
        }
        // Never later than the run itself; asking again does not add time.
        run.attested = Some(Attested { at: now, expires_at: run.expires_at, evidence: digest.into() });
        (
            true,
            Ok(json!({"run_id": run.run_id, "kind": run.kind, "attested_at": now, "source": "user_observed",
            "origin": if run.mock() { "mock" } else { "unverified" }, "steps": run.steps().iter().map(|(s, _)| *s).collect::<Vec<_>>()})),
        )
    })?;
    let summary = done.unwrap_or_else(|| err("STATE", "không đọc được lượt xác minh"))?;
    private_dir(&paths.state.join("verified"))?;
    let bytes = serde_json::to_vec_pretty(&summary).expect("serializable");
    atomic_write(&success_path(paths, workspace_id), &bytes, 0o600)?;
    Ok(id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Run {
        serde_json::from_value(json!({"schema_version": 1, "run_id": "r", "kind": "product", "workspace_id": "w", "task_id": "t",
            "generation": 1, "issued_at": 1000, "expires_at": 1000 + RUN_TTL, "last_seen_at": 1000, "nonce_sha256": "", "account_epoch": "",
            "revoked": null, "ping": null, "reads": {}, "red_before": false, "proposals": {}, "applied": null, "tested_at": null,
            "diffed_at": null, "attested": null}))
        .unwrap()
    }

    #[test]
    fn a_run_ends_exactly_at_its_deadline_and_distrusts_the_clock() {
        let mut r = run();
        assert_eq!(r.invalid("", 1000 + RUN_TTL - 1), None);
        assert!(r.invalid("", 1000 + RUN_TTL).unwrap().contains("hết hạn"));
        assert!(r.invalid("", 1000 + RUN_TTL + 1).is_some());
        assert_eq!(r.invalid("", 1000 - SKEW), None);
        assert!(r.invalid("", 1000 - SKEW - 1).unwrap().contains("đồng hồ"));
        assert!(r.invalid("", 0).is_some());
        assert!(r.invalid("khác", 1001).unwrap().contains("đăng nhập"));
        r.last_seen_at = 1500;
        assert!(r.invalid("", 1200).unwrap().contains("đồng hồ"));
        for bad in [1000, 999, 1000 + RUN_TTL + 1] {
            r = run();
            r.expires_at = bad;
            assert!(r.invalid("", 998).is_some() && r.invalid("", 1001).is_some(), "{bad}");
        }
    }

    #[test]
    fn an_attestation_covers_only_what_was_shown() {
        let mut r = run();
        let of = |r: &Run, expires_at| Some(Attested { at: 1001, expires_at, evidence: r.digest() });
        r.attested = of(&r, r.expires_at);
        assert!(r.attested(1002).is_some());
        assert!(r.attested(r.expires_at).is_none());
        r.reads.insert("a".into(), "b".into());
        assert!(r.attested(1002).is_none(), "evidence changed");
        r.attested = of(&r, r.expires_at + 1);
        assert!(r.attested(1002).is_none(), "outlives its run");
        r.attested = of(&r, r.expires_at);
        assert!(r.attested(1001 - SKEW - 1).is_none(), "from the future");
    }

    #[test]
    fn steps_count_only_in_causal_order_and_on_the_same_tree() {
        let ask = |tool: &str, args: Value| Asked::of(tool, &args);
        let none = Asked::default();
        let change = json!({"summary": "s", "changes": [{"path": "a", "old_sha256": "h0"}]});
        let (read, proposed) = (json!({"path": "a", "sha256": "h0"}), json!({"patch_sha256": "p", "approved": true}));
        let green = |tree: &str| json!({"outcome": "passed", "task_status": "DONE", "tree": tree});

        // A patch written without reading the file it changes, and one against another version of it.
        let mut r = run();
        assert!(!r.advance("propose_patch", &ask("propose_patch", change.clone()), &proposed, None, 1));
        r.advance("read_slice", &none, &json!({"path": "a", "sha256": "cũ"}), None, 1);
        assert!(!r.advance("propose_patch", &ask("propose_patch", change.clone()), &proposed, None, 1));

        r.advance("read_slice", &none, &read, None, 2);
        assert!(r.advance("propose_patch", &ask("propose_patch", change), &proposed, None, 3));
        // Neither a green test nor a diff counts before the write.
        assert!(!r.advance("run_named_test", &none, &green("t0"), None, 4));
        assert!(!r.advance("git_diff", &none, &json!({"sha256": "t0"}), None, 5));
        assert!(r.advance("run_named_test", &none, &json!({"outcome": "failed", "tree": "t0"}), None, 6) && r.red_before);
        let apply = ask("apply_approved_patch", json!({"patch_sha256": "p"}));
        r.advance("apply_approved_patch", &apply, &json!({"tree": "t1"}), None, 7);
        assert!(!r.advance("git_diff", &none, &json!({"sha256": "t1"}), None, 8), "diff before the test");
        assert!(!r.advance("run_named_test", &none, &json!({"outcome": "failed", "tree": "t1"}), None, 9));
        assert!(!r.advance("run_named_test", &none, &green("t2"), None, 9), "another tree");
        assert!(r.advance("run_named_test", &none, &green("t1"), None, 10));
        assert!(!r.advance("git_diff", &none, &json!({"sha256": "t2"}), None, 11));
        assert!(r.advance("git_diff", &none, &json!({"sha256": "t1"}), None, 12));
        r.ping = Some(Ping { at: 1, connection: "c".into(), client: "x".into(), mock: true });
        assert!(r.complete());
        // A second write makes the earlier result history.
        let other = ask("apply_approved_patch", json!({"patch_sha256": "không rõ"}));
        r.advance("apply_approved_patch", &other, &json!({"tree": "t3"}), None, 13);
        assert!(!r.complete());
    }
}
