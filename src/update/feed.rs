use super::*;
use crate::util::broken;
use rustix::fs::{Mode, OFlags, open, openat};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;

const DAY: u64 = 86_400;
const MANIFEST: &str = "stable.json";
const JOURNAL: &str = "activation.json";
const BUNDLE: &str = "FEED-BUNDLE.json";
const SCHEMA: &str = "schema/response.v1.schema.json";
const LOCAL_LIMIT: u64 = 64 << 10;
const TARGET: &str = "x86_64-unknown-linux-gnu";

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Auto {
    On,
    Off,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Check,
    Apply,
    Tick,
}

#[derive(Default, Deserialize, Serialize)]
struct State {
    source: Option<PathBuf>,
    auto: bool,
    pin: Option<String>,
    last_check: Option<u64>,
    next_check: Option<u64>,
    outcome: Option<String>,
    reason: Option<String>,
    candidate: Option<String>,
    failures: u8,
    floor: Option<String>,
    rejected: Option<String>,
    observed_trigger: bool,
    last_applied: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    data_schema: u32,
    plugin_api: u32,
    tunnel_protocol: u32,
    plugin_tui_sha256: String,
    plugin_server_sha256: String,
    mcp_app_sha256: String,
    schema_sha256: String,
}

pub(super) fn contract() -> Contract {
    Contract {
        data_schema: 1,
        plugin_api: crate::PROTOCOL,
        tunnel_protocol: 1,
        plugin_tui_sha256: sha256(include_bytes!("../../plugin/ntl-web/tui.tsx")),
        plugin_server_sha256: sha256(include_bytes!("../../plugin/ntl-web/server.ts")),
        mcp_app_sha256: sha256(include_bytes!("../relay.html")),
        schema_sha256: sha256(include_bytes!("../../schema/response.v1.schema.json")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    channel: String,
    issued_at: u64,
    expires_at: u64,
    version: String,
    target: String,
    requires_glibc: String,
    artifact: String,
    size: u64,
    sha256: String,
    contract: Contract,
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn stable_version(value: &str) -> Option<Vec<u64>> {
    let (parts, pre) = version_key(value)?;
    (pre.is_empty() && parts.iter().map(u64::to_string).collect::<Vec<_>>().join(".") == value).then_some(parts)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Res<Option<T>> {
    match File::open(path) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(4 << 20).read_to_end(&mut bytes).map_err(io(path.display()))?;
            parse_json(&bytes, &path.display().to_string()).map(Some)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(path.display())(e)),
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(bytes: &[u8], what: &str) -> Res<T> {
    serde_json::from_slice(bytes).map_err(|e| NtlError { code: "SCHEMA", message: format!("{what}: {e}") })
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Res<()> {
    let bytes = serde_json::to_vec(value).expect("serializable updater record");
    atomic_write(path, &bytes, 0o600)?;
    sync_dir(path.parent().expect("updater record parent"))
}

fn state_path(paths: &Paths) -> PathBuf {
    paths.shared().state.join("stable-update.json")
}

fn state(paths: &Paths) -> Res<State> {
    Ok(read_json(&state_path(paths))?.unwrap_or_default())
}

fn save(paths: &Paths, state: &State) -> Res<()> {
    write_json(&state_path(paths), state)
}

fn owned_feed(path: &Path) -> Res<PathBuf> {
    let directory = fs::canonicalize(path).map_err(io(path.display()))?;
    let meta = directory.metadata().map_err(io(directory.display()))?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::getuid().as_raw()
        || meta.mode() & 0o022 != 0
        || directory.ancestors().any(|p| p.join(".git").exists())
    {
        return err("PATH", "nguồn stable phải do bạn sở hữu, không cho nhóm/người khác ghi và nằm ngoài cây Git");
    }
    Ok(directory)
}

pub(super) fn set_feed(paths: &Paths, directory: &Path) -> Res<Value> {
    let _lock = lock(paths)?;
    let source = owned_feed(directory)?;
    if source.starts_with(versions_dir(paths)) {
        return err("PATH", "không đặt nguồn phát hành trong thư mục cài đặt NTL");
    }
    let mut state = state(paths)?;
    state.source = Some(source);
    state.last_check = None;
    state.next_check = None;
    state.candidate = None;
    state.outcome = None;
    state.reason = None;
    state.observed_trigger = false;
    state.failures = 0;
    save(paths, &state)?;
    status(paths)
}

pub(super) fn set_auto(paths: &Paths, action: Auto) -> Res<Value> {
    let _lock = lock(paths)?;
    let mut state = state(paths)?;
    state.auto = matches!(action, Auto::On);
    if state.auto {
        state.next_check = None;
    }
    save(paths, &state)?;
    status(paths)
}

pub(super) fn pin(paths: &Paths, clear: bool) -> Res<Value> {
    let _lock = lock(paths)?;
    let mut state = state(paths)?;
    state.pin = if clear {
        None
    } else {
        Some(
            current(&versions_dir(paths))?
                .ok_or_else(|| NtlError { code: "STATE", message: "chưa có bộ NTL active".into() })?,
        )
    };
    state.next_check = None;
    save(paths, &state)?;
    status(paths)
}

pub(super) fn keep_previous(paths: &Paths, versions: &Path, version: &str) -> Res<bool> {
    let s = state(paths)?;
    Ok(s.source.is_some() && s.pin.is_none() && previous(versions).as_deref() == Some(version))
}

pub(crate) fn status(paths: &Paths) -> Res<Value> {
    let state = state(paths)?;
    let versions = versions_dir(paths);
    let active = current(&versions)?;
    let process_exe = std::env::current_exe().and_then(fs::canonicalize).ok();
    let active_exe = active.as_ref().map(|v| versions.join(v).join("ntl")).and_then(|p| fs::canonicalize(p).ok());
    let trusted = signers_file(paths).is_file();
    let journal: Option<Journal> = read_json(&versions.join(JOURNAL))?;
    let phase = journal.as_ref().map(|j| j.phase);
    let code = if phase == Some(Phase::Pending) {
        "RECOVERY_PENDING"
    } else if state.source.is_none() || !trusted {
        "NO_TRUSTED_FEED"
    } else if state.pin.is_some() {
        "PINNED"
    } else if !state.auto {
        "AUTO_OFF"
    } else if state.outcome.as_deref().is_some_and(|s| !matches!(s, "CURRENT" | "SWITCHED" | "AVAILABLE")) {
        state.outcome.as_deref().unwrap_or("AUTO_CONFIGURED")
    } else if state.observed_trigger {
        "AUTO_ACTIVE"
    } else {
        "AUTO_CONFIGURED"
    };
    Ok(json!({"status": code, "status_code": code, "last_result": state.outcome, "reason": state.reason,
        "active": active, "running": env!("CARGO_PKG_VERSION"), "running_path": process_exe,
        "restart_pending": active_exe.is_some() && active_exe != process_exe,
        "candidate": state.candidate, "last_known_good": previous(&versions), "source": state.source,
        "auto": state.auto, "pin": state.pin, "trusted_key_configured": trusted,
        "trigger_available": active_exe.is_some(), "trigger_observed": state.observed_trigger,
        "last_check": state.last_check, "next_check": state.next_check, "last_applied": state.last_applied,
        "journal": phase, "quarantined_sha256": state.rejected}))
}

pub(crate) fn trigger_on_launch(paths: &Paths) {
    let versions = versions_dir(paths);
    if state(paths).is_ok_and(|s| s.auto && s.pin.is_none() && s.source.is_some() && due(&s)) {
        let mut command = Command::new("/usr/bin/timeout");
        let mut path = paths.home.join(".opencode/bin").into_os_string();
        path.push(":/usr/local/bin:/usr/bin:/bin");
        command
            .args(["--kill-after=5", "240"])
            .arg(versions.join("current/ntl"))
            .args(["--json", "update", "tick"])
            .env_clear()
            .env("HOME", &paths.home)
            .env("PATH", path)
            .envs(paths.inherited())
            .current_dir(&paths.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Ok(mut child) = command.spawn() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

fn due(s: &State) -> bool {
    s.next_check.is_none_or(|next| next <= now())
}

fn local_file(dir: &File, name: &str, limit: u64) -> Res<Vec<u8>> {
    let fd = openat(dir, name, OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK, Mode::empty())
        .map_err(|e| io(name)(e.into()))?;
    let file = File::from(fd);
    let meta = file.metadata().map_err(io(name))?;
    if !meta.is_file() || meta.len() > limit {
        return err("LIMIT", format!("{name}: cần tệp thường và không vượt {limit} byte"));
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut data).map_err(io(name))?;
    if data.len() as u64 > limit {
        return err("LIMIT", format!("{name}: tệp lớn quá giới hạn"));
    }
    Ok(data)
}

fn discover(paths: &Paths, source: &Path) -> Res<(File, Manifest)> {
    let source = owned_feed(source)?;
    let dir = open(&source, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
        .map(File::from)
        .map_err(|e| io(source.display())(e.into()))?;
    let bytes = local_file(&dir, MANIFEST, LOCAL_LIMIT)?;
    let signature = local_file(&dir, "stable.json.sig", LOCAL_LIMIT)?;
    let parent = paths.shared().state;
    let sig = parent.join(format!(".stable-sig-{}", random_hex(8)?));
    atomic_write(&sig, &signature, 0o600)?;
    let valid = verify_signature(&signers_file(paths), &sig, &bytes);
    let _ = fs::remove_file(sig);
    if !valid? {
        return err("UNAUTHORIZED", "chữ ký manifest stable không hợp lệ");
    }
    let item: Manifest = parse_json(&bytes, MANIFEST)?;
    if item.format != 1
        || item.channel != "stable"
        || stable_version(&item.version).is_none()
        || item.artifact != format!("ntl-{}-{}.tar.gz", item.version, item.sha256)
        || !valid_hash(&item.sha256)
        || item.size == 0
        || item.size > MAX_PACKAGE
    {
        return err("SCHEMA", "manifest stable có định dạng, tên gói hoặc kích thước không hợp lệ");
    }
    let at = now();
    if item.issued_at > at.saturating_add(300)
        || item.expires_at <= at
        || item.expires_at <= item.issued_at
        || item.expires_at - item.issued_at > 30 * DAY
    {
        return err("EXPIRED", "manifest stable đã hết hạn hoặc thời điểm phát hành không hợp lệ");
    }
    let ours = contract();
    let abi = &item.contract;
    if item.target != TARGET
        || std::env::consts::OS != "linux"
        || std::env::consts::ARCH != "x86_64"
        || abi.data_schema != ours.data_schema
        || abi.plugin_api != ours.plugin_api
        || abi.tunnel_protocol != ours.tunnel_protocol
        || [&abi.plugin_tui_sha256, &abi.plugin_server_sha256, &abi.mcp_app_sha256, &abi.schema_sha256]
            .into_iter()
            .any(|hash| !valid_hash(hash))
    {
        return err("INCOMPATIBLE", "bộ stable không khớp nền tảng hoặc hợp đồng dữ liệu/plugin/tunnel");
    }
    Ok((dir, item))
}

fn attempt(paths: &Paths, s: &mut State, action: Action) -> Res<&'static str> {
    let versions = versions_dir(paths);
    let Some(source) = &s.source else { return Ok("NO_TRUSTED_FEED") };
    if !signers_file(paths).is_file() {
        return Ok("NO_TRUSTED_FEED");
    }
    let old = current(&versions)?;
    let Some(active) = old.as_deref() else { return Ok("NO_ACTIVE_BASE") };
    if action != Action::Check && s.pin.is_some() {
        return Ok("PINNED");
    }
    let (dir, item) = discover(paths, source)?;
    let new = stable_version(&item.version).expect("validated manifest version");
    let (active_number, active_pre) = version_key(active).expect("validated current version");
    if new < active_number || s.floor.as_ref().and_then(|v| stable_version(v)).is_some_and(|floor| new < floor) {
        return err("REPLAY", "manifest thấp hơn bản đã kích hoạt trước đây");
    }
    if new == active_number && active_pre.is_empty() {
        if let Some(record) = staged(&versions.join(active))
            && record.package_sha256 != item.sha256
        {
            return err("CONFLICT", "bản stable trùng phiên bản active nhưng khác hash");
        }
        s.candidate = None;
        return Ok("CURRENT");
    }
    if s.floor.as_ref().and_then(|v| stable_version(v)).is_some_and(|floor| new == floor) {
        return err("REPLAY", "bản đã từng kích hoạt; không tự cài lại sau rollback");
    }
    if s.rejected.as_deref() == Some(&item.sha256) {
        return err("QUARANTINED", "đã cách ly nội dung ứng viên này");
    }
    s.candidate = Some(item.version.clone());
    let package = if let Ok(staged_dir) = installed(&versions, &item.version) {
        if staged(&staged_dir).is_some_and(|r| r.package_sha256 == item.sha256) {
            verify_staged(&staged_dir, &item.contract)?;
            None
        } else {
            return other_bytes(&item.version);
        }
    } else {
        let bytes = local_file(&dir, &item.artifact, item.size)?;
        let hash = sha256(&bytes);
        if bytes.len() as u64 != item.size || hash != item.sha256 {
            return err("UNAUTHORIZED", "kích thước/hash gói stable không khớp manifest");
        }
        let package = parse_package(bytes, hash)?;
        if package.build.version != item.version
            || package.build.target != item.target
            || package.build.requires_glibc != item.requires_glibc
            || !glibc_ok(&package.build, glibc_present().as_deref())
        {
            return err("INCOMPATIBLE", "BUILD.json hoặc glibc không khớp manifest/máy");
        }
        Some(package)
    };
    if action == Action::Check {
        return Ok("AVAILABLE");
    }
    if let Some(package) = package
        && let Err(e) = stage_package(paths, package, "VALID", Some(&item.contract))
    {
        if matches!(e.code, "BLOCKED" | "INCOMPATIBLE" | "SCHEMA" | "UNAUTHORIZED") {
            s.rejected = Some(item.sha256);
        }
        return Err(e);
    }
    let ensure_host = || {
        let work = versions.join(format!(".stage-host-{}", random_hex(6)?));
        private_dir(&work)?;
        let result = host_probe(&versions.join(&item.version).join("ntl"), &work);
        let _ = fs::remove_dir_all(&work);
        result
    };
    ensure_host()?;
    let _exclusive = exclusive_activation(paths)?;
    refuse_busy(paths)?;
    // Old and new declare an identical on-disk format. No live data are migrated or restored by the updater.
    installed(&versions, active)?;
    if let Some(record) = staged(&versions.join(active))
        && file_sha256(&versions.join(active).join("ntl"))? != record.binary_sha256
    {
        return err("CONFLICT", "binary dự phòng active đã đổi sau khi stage");
    }
    let _backup = backup(paths, &versions)?;
    activate(paths, &versions, Some(active), &item.version, Some(item.contract), false, false)?;
    // recover() records the transition and replay floor independently before releasing the activation lease.
    let saved = state(paths)?;
    s.floor = saved.floor;
    s.last_applied = saved.last_applied;
    s.rejected = saved.rejected;
    s.candidate = None;
    Ok("SWITCHED")
}

pub(super) fn run(paths: &Paths, action: Action) -> Res<Value> {
    let lock = if action == Action::Tick {
        let file = lock_file(paths, "update.lock")?;
        match file.try_lock() {
            Ok(()) => file,
            Err(std::fs::TryLockError::WouldBlock) => return Ok(json!({"status": "CHECK_IN_PROGRESS"})),
            Err(std::fs::TryLockError::Error(e)) => return Err(io("update.lock")(e)),
        }
    } else {
        lock(paths)?
    };
    let _lock = lock;
    let versions = versions_dir(paths);
    if pending(&versions)? {
        let _exclusive = exclusive_activation(paths)?;
        recover(paths, &versions)?;
    }
    sweep(&versions);
    let mut s = state(paths)?;
    if action == Action::Tick {
        if !s.auto {
            return Ok(json!({"status": "AUTO_OFF"}));
        }
        if s.pin.is_some() {
            return Ok(json!({"status": "PINNED"}));
        }
        if !due(&s) {
            return Ok(json!({"status": "NOT_DUE", "next_check": s.next_check}));
        }
    }
    s.last_check = Some(now());
    s.candidate = None;
    // Record cadence before external I/O so crashes do not produce rapid repeated execution.
    s.next_check = Some(now().saturating_add(DAY));
    save(paths, &s)?;
    let result = attempt(paths, &mut s, action);
    if pending(&versions)? {
        return result.map(|status| json!({"status": status}));
    }
    let outcome = match &result {
        Ok(status) => {
            s.failures = 0;
            s.reason = None;
            s.observed_trigger |= action == Action::Tick && matches!(*status, "SWITCHED" | "CURRENT");
            *status
        }
        Err(e) => {
            s.reason = Some(e.message.clone());
            s.failures = s.failures.saturating_add(1);
            if e.code == "BUSY" {
                s.next_check = Some(now().saturating_add(300));
                "DEFERRED_BUSY"
            } else if e.code == "IO" {
                let delay = (900u64 << s.failures.min(7)).min(DAY);
                s.next_check = Some(now().saturating_add(delay));
                e.code
            } else {
                e.code
            }
        }
    };
    s.outcome = Some(outcome.into());
    save(paths, &s)?;
    match result {
        Err(e) if e.code != "BUSY" => Err(e),
        _ => Ok(json!({"status": outcome, "active": current(&versions)?, "candidate": s.candidate,
            "last_check": s.last_check, "next_check": s.next_check, "reason": s.reason})),
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Phase {
    Pending,
    Committed,
    Aborted,
    RolledBack,
}

#[derive(Deserialize, Serialize)]
struct Journal {
    from: Option<String>,
    to: String,
    contract: Option<Contract>,
    rollback: bool,
    #[serde(default)]
    install: bool,
    phase: Phase,
}

pub(super) fn pending(versions: &Path) -> Res<bool> {
    Ok(read_json::<Journal>(&versions.join(JOURNAL))?.is_some_and(|j| j.phase == Phase::Pending))
}

fn pointer(versions: &Path, version: &str) -> Res<()> {
    let temp = versions.join(format!(".current-{}", random_hex(6)?));
    symlink(version, &temp).map_err(io(temp.display()))?;
    fs::rename(&temp, versions.join("current")).map_err(io("current"))?;
    sync_dir(versions)
}

pub(super) fn activate(
    paths: &Paths,
    versions: &Path,
    from: Option<&str>,
    to: &str,
    contract: Option<Contract>,
    rollback: bool,
    install: bool,
) -> Res<()> {
    let journal = Journal { from: from.map(str::to_string), to: to.into(), contract, rollback, install, phase: Phase::Pending };
    write_json(&versions.join(JOURNAL), &journal)?;
    fault("before-update-pointer");
    broken("update-pointer")?;
    pointer(versions, to)?;
    fault("after-update-pointer");
    recover(paths, versions)
}

pub(super) fn recover(paths: &Paths, versions: &Path) -> Res<()> {
    let path = versions.join(JOURNAL);
    let Some(mut j) = read_json::<Journal>(&path)? else { return Ok(()) };
    if j.phase != Phase::Pending {
        return Ok(());
    }
    let active = current(versions)?;
    if active == j.from {
        j.phase = Phase::Aborted;
        write_json(&path, &j)?;
        return Ok(());
    }
    if active.as_deref() != Some(&j.to) {
        return err("CONFLICT", "current thay đổi ngoài journal; không thể tự phục hồi");
    }
    let candidate = installed(versions, &j.to);
    if let Some(contract) = &j.contract {
        let checked = candidate.and_then(|dir| {
            verify_staged(&dir, contract)?;
            let work = versions.join(format!(".stage-recover-{}", random_hex(6)?));
            private_dir(&work)?;
            let result = probe(&versions.join("current/ntl"), &work, &["--version"]);
            let _ = fs::remove_dir_all(&work);
            if result? != format!("ntl {}", j.to) {
                return err("INCOMPATIBLE", "binary active không tự nhận đúng bản");
            }
            Ok(())
        });
        let mut state = state(paths)?;
        match checked {
            Ok(()) => {
                state.floor = Some(j.to.clone());
                state.last_applied = Some(now());
                state.candidate = None;
                state.outcome = Some("SWITCHED".into());
                state.reason = None;
                save(paths, &state)?;
            }
            Err(error) => {
                let from = j
                    .from
                    .as_deref()
                    .ok_or_else(|| NtlError { code: "STATE", message: "không có bản dự phòng".into() })?;
                installed(versions, from)?;
                state.rejected = staged(&versions.join(&j.to)).map(|r| r.package_sha256);
                state.candidate = None;
                state.outcome = Some("ROLLED_BACK".into());
                state.reason = Some(error.message);
                save(paths, &state)?;
                pointer(versions, from)?;
                j.phase = Phase::RolledBack;
                write_json(&path, &j)?;
                return err("ROLLED_BACK", "bản mới không qua kiểm sau đổi; đã quay về bộ trước");
            }
        }
    } else {
        let dir = candidate?;
        if j.install {
            // Replay only with the exact installer that prepared the journal, never an older plugin.
            if file_sha256(&std::env::current_exe().map_err(io("current_exe"))?)? != file_sha256(&dir.join("ntl"))? {
                return err("RESTART_PENDING", "tiếp tục bằng current/ntl của bộ đang kích hoạt");
            }
            if let Err(error) = crate::install::install(paths, false, true) {
                if let Some(from) = &j.from {
                    pointer(versions, from)?;
                } else {
                    fs::remove_file(versions.join("current")).map_err(io("current"))?;
                    sync_dir(versions)?;
                }
                j.phase = Phase::RolledBack;
                write_json(&path, &j)?;
                return Err(error);
            }
        }
        if j.rollback {
            let mut state = state(paths)?;
            if state.source.is_some() {
                state.pin = Some(j.to.clone());
                save(paths, &state)?;
            }
        }
    }
    if let Some(from) = &j.from {
        atomic_write(&versions.join("previous"), from.as_bytes(), 0o600)?;
    }
    j.phase = Phase::Committed;
    write_json(&path, &j)
}

#[derive(Deserialize, Serialize)]
struct Bundle {
    contract: Contract,
    files: BTreeMap<PathBuf, String>,
}

fn inventory(dir: &Path, root: &Path, sync: bool, files: &mut BTreeMap<PathBuf, String>) -> Res<()> {
    for entry in fs::read_dir(dir).map_err(io(dir.display()))? {
        let entry = entry.map_err(io(dir.display()))?;
        let path = entry.path();
        let rel = path.strip_prefix(root).expect("inside root");
        if rel == Path::new(BUNDLE) || rel == Path::new("STAGED.json") {
            continue;
        }
        let kind = entry.file_type().map_err(io(path.display()))?;
        if kind.is_dir() {
            inventory(&path, root, sync, files)?;
        } else if kind.is_file() {
            if files.len() >= MAX_ENTRIES {
                return err("LIMIT", "bộ có quá nhiều tệp");
            }
            let mut file = File::open(&path).map_err(io(path.display()))?;
            let metadata = file.metadata().map_err(io(path.display()))?;
            if metadata.len() > MAX_UNPACKED || metadata.nlink() != 1 {
                return err("PATH", "tệp bộ không hợp lệ");
            }
            let mut hash = Sha256::new();
            let mut buffer = [0u8; 65536];
            loop {
                let count = file.read(&mut buffer).map_err(io(path.display()))?;
                if count == 0 {
                    break;
                }
                hash.update(&buffer[..count]);
            }
            if sync {
                file.sync_all().map_err(io(path.display()))?;
            }
            let mut encoded = String::with_capacity(64);
            for byte in hash.finalize() {
                use std::fmt::Write;
                let _ = write!(encoded, "{byte:02x}");
            }
            files.insert(rel.to_owned(), encoded);
        } else {
            return err("PATH", "bộ chỉ được chứa thư mục và tệp thường");
        }
    }
    if sync {
        sync_dir(dir)?;
    }
    Ok(())
}

pub(super) fn record_bundle(dir: &Path, home: &Path, contract: &Contract) -> Res<()> {
    if dir.join(BUNDLE).symlink_metadata().is_ok() || dir.join("STAGED.json").symlink_metadata().is_ok() {
        return err("PATH", "gói không được chứa bản ghi cài đặt");
    }
    let mut files = BTreeMap::new();
    inventory(dir, dir, true, &mut files)?;
    if files.get(Path::new(SCHEMA)) != Some(&contract.schema_sha256) {
        return err("INCOMPATIBLE", "schema trong gói không khớp manifest");
    }
    let binary = dir.join("ntl");
    let actual: Contract = parse_json(probe(&binary, home, &["--json", "update", "contract"])?.as_bytes(), "hợp đồng ứng viên")?;
    if &actual != contract {
        return err("INCOMPATIBLE", "plugin/MCP/schema nhúng không khớp manifest");
    }
    write_json(&dir.join(BUNDLE), &Bundle { contract: contract.clone(), files })
}

pub(super) fn verify_staged(dir: &Path, contract: &Contract) -> Res<()> {
    let report: Bundle = read_json(&dir.join(BUNDLE))?
        .ok_or_else(|| NtlError { code: "INCOMPATIBLE", message: "ứng viên chưa có bản ghi kiểm bộ stable".into() })?;
    let mut files = BTreeMap::new();
    inventory(dir, dir, false, &mut files)?;
    if &report.contract != contract || report.files != files {
        return err("CONFLICT", "nội dung bộ stable đã thay đổi");
    }
    Ok(())
}

/// Network- and credential-free candidate probe. The empty home is the only writable persistent mount.
pub(super) fn probe(binary: &Path, home: &Path, args: &[&str]) -> Res<String> {
    jail_probe(binary, home, args, None)
}

fn host_probe(binary: &Path, home: &Path) -> Res<()> {
    let host = std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p).filter(|dir| dir.is_absolute()).find_map(|dir| {
            fs::canonicalize(dir.join("opencode"))
                .ok()
                .filter(|p| p.metadata().is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0))
        })
    });
    if host.is_none() && !cfg!(debug_assertions) {
        return err("INCOMPATIBLE", "không tìm thấy OpenCode thực thi để kiểm tương thích");
    }
    let answer = jail_probe(binary, home, &["--json", "opencode-check"], host.as_deref())?;
    let ready: Value = parse_json(answer.as_bytes(), "kiểm OpenCode ngoại tuyến")?;
    if ready["status"] != "READY" {
        return err("INCOMPATIBLE", "OpenCode chưa qua kiểm tương thích ngoại tuyến");
    }
    Ok(())
}

fn jail_probe(binary: &Path, home: &Path, args: &[&str], host: Option<&Path>) -> Res<String> {
    let mut jail = Command::new("/usr/bin/bwrap");
    // The debug test harness supplies a fixture wrapper in order to exercise release transactions
    // on build hosts whose kernel does not permit unprivileged network namespaces.
    if cfg!(debug_assertions)
        && let Some(wrapper) = std::env::var_os("NTL_TEST_UPDATE_JAIL")
    {
        jail = Command::new(wrapper);
    }
    jail.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]);
    for dir in ["/usr", "/lib", "/lib64", "/bin", "/etc/ld.so.cache"] {
        jail.args(["--ro-bind-try", dir, dir]);
    }
    let path = if let Some(host) = host {
        jail.arg("--ro-bind").arg(host).arg("/oc-bin/opencode");
        "/oc-bin:/usr/local/bin:/usr/bin:/bin"
    } else {
        "/usr/local/bin:/usr/bin:/bin"
    };
    jail.arg("--ro-bind")
        .arg(binary)
        .arg("/ntl")
        .arg("--bind")
        .arg(home)
        .arg("/home/probe")
        .args(["--chdir", "/home/probe", "--setenv", "HOME", "/home/probe", "--setenv", "PATH", path, "--", "/ntl"])
        .args(args);
    super::probe_output(jail, home, args)
}
