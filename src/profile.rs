//! Account profiles. One profile is one ChatGPT account the user signed in to by hand, with its own browser, tunnel,
//! key, sessions, proofs, projects, cost log and settings, each in its own directories (`Paths::for_profile`). Nothing
//! is ever copied between them, and ntl never switches by itself.
//!
//! The default profile keeps the directories of 0.5, which therefore also hold `profiles/` and the shared registry.
use crate::config::{DEFAULT_PROFILE, Paths, Project, valid_profile};
use crate::util::{Res, atomic_write, err, io, now, private_dir, random_hex};
use crate::{browser, evidence, policy, relay, tunnel, web_host};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const MAX_LABEL: usize = 40;

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Các hồ sơ, hồ sơ đang chọn và tình trạng của từng hồ sơ
    List,
    /// Thêm một hồ sơ trống cho một tài khoản ChatGPT khác
    Add { label: String },
    /// Chuyển sang hồ sơ khác, theo ID hoặc tên
    Use {
        profile: String,
        /// Hủy yêu cầu đang chạy của hồ sơ hiện tại rồi mới chuyển
        #[arg(long)]
        cancel_running: bool,
        /// Để tunnel của hồ sơ hiện tại tiếp tục chạy
        #[arg(long)]
        keep_tunnel: bool,
        /// Chỉ cho xem sẽ làm gì
        #[arg(long)]
        dry_run: bool,
    },
    /// Đổi tên hiển thị. Thư mục giữ nguyên
    Rename { profile: String, label: String },
    /// Không cho chuyển sang hồ sơ này, và ngắt tunnel của nó. Dữ liệu giữ nguyên
    Disable { profile: String },
    /// Cho dùng lại hồ sơ đã tắt
    Enable { profile: String },
    /// Xóa hẳn một hồ sơ: đăng nhập, khóa, phiên, dự án đã tin cậy và worktree của nó
    Remove {
        profile: String,
        /// Đồng ý xóa mà không hỏi lại
        #[arg(long)]
        yes: bool,
    },
    /// Chuyển từ 0.5: không dời gì, ghi danh sách hồ sơ và sao lưu cấu hình (không gồm khóa) một lần
    Migrate {
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    label: String,
    created_at: u64,
    #[serde(default)]
    disabled: bool,
}

#[derive(Serialize, Deserialize)]
struct Registry {
    schema_version: u32,
    profiles: Vec<Entry>,
}

fn registry_path(shared: &Paths) -> PathBuf {
    shared.config.join("profiles.json")
}

/// A missing file means only the default profile. A damaged one is refused rather than overwritten, because writing over
/// it would orphan every other profile's sign-in and key.
fn load(shared: &Paths) -> Res<Registry> {
    let path = registry_path(shared);
    let mut registry = match fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Registry { schema_version: 1, profiles: vec![] },
        Err(e) => return Err(io(path.display())(e)),
        Ok(bytes) => match serde_json::from_slice::<Registry>(&bytes) {
            // An id names directories, one of which `remove` deletes. Only ids of ntl's own shape are believed.
            Ok(r)
                if r.schema_version == 1 && {
                    let mut ids = HashSet::new();
                    r.profiles.iter().all(|p| valid_profile(&p.id) && ids.insert(p.id.as_str()))
                } =>
            {
                r
            }
            _ => return err("CONFIG", format!("{} bị hỏng. Sửa hoặc khôi phục tệp này; ntl không ghi đè nó", path.display())),
        },
    };
    if !registry.profiles.iter().any(|p| p.id == DEFAULT_PROFILE) {
        let default = Entry { id: DEFAULT_PROFILE.into(), label: DEFAULT_PROFILE.into(), created_at: 0, disabled: false };
        registry.profiles.insert(0, default);
    }
    Ok(registry)
}

fn save(shared: &Paths, registry: &Registry) -> Res<()> {
    private_dir(&shared.config)?;
    atomic_write(&registry_path(shared), &serde_json::to_vec_pretty(registry).expect("serializable"), 0o600)
}

fn lock(shared: &Paths) -> Res<File> {
    let dir = shared.state.join("locks");
    private_dir(&dir)?;
    let path = dir.join("profiles.lock");
    let file = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    file.lock().map_err(io(path.display()))?;
    Ok(file)
}

/// The profile the user chose, whatever this process was told through its environment.
pub(crate) fn chosen(shared: &Paths) -> String {
    let saved = fs::read_to_string(shared.config.join("active-profile")).ok().map(|p| p.trim().to_string());
    saved.filter(|p| valid_profile(p)).unwrap_or_else(|| DEFAULT_PROFILE.into())
}

/// `NTL_PROFILE` when it points somewhere else than the saved choice, and what that means.
fn overridden(shared: &Paths) -> (Option<String>, Option<String>) {
    let told = std::env::var("NTL_PROFILE").ok().filter(|p| valid_profile(p) && *p != chosen(shared));
    let note = told.as_ref().map(|id| {
        format!(
            "NTL_PROFILE={id} trong môi trường đang thắng lựa chọn đã lưu: lệnh chạy từ đây vẫn dùng hồ sơ {id}. \
             Chạy unset NTL_PROFILE để theo ntl profile use"
        )
    });
    (told, note)
}

/// Startup of profile-bound operations must not accept removed or disabled profiles from a stale environment.
pub(crate) fn require_enabled(paths: &Paths) -> Res<()> {
    let registry = load(&paths.shared())?;
    let entry = registry.profiles.iter().find(|p| p.id == paths.profile);
    if !entry.is_some_and(|p| !p.disabled) {
        return err("STATE", "hồ sơ không tồn tại hoặc đã tắt. Xem: ntl profile list");
    }
    Ok(())
}

fn position(registry: &Registry, key: &str) -> Res<usize> {
    let by_id = registry.profiles.iter().position(|p| p.id == key);
    by_id
        .or_else(|| registry.profiles.iter().position(|p| p.label == key))
        .map_or_else(|| err("STATE", format!("không có hồ sơ {key}. Xem: ntl profile list")), Ok)
}

/// `own` is the id of the profile being labelled, if it exists already.
fn label(registry: &Registry, text: &str, own: Option<&str>) -> Res<String> {
    let text = text.trim();
    let length = text.chars().count();
    if length == 0 || length > MAX_LABEL || text.chars().any(char::is_control) || policy::has_hidden_chars(text) {
        return err("SCHEMA", format!("tên hồ sơ cần từ 1 đến {MAX_LABEL} ký tự in được"));
    }
    // A label that reads like an id would make `use`, and worse `remove`, ambiguous.
    if valid_profile(text) && own != Some(text) {
        return err("SCHEMA", "tên hồ sơ không được giống một ID (default hoặc 8 ký tự hex)");
    }
    let lower = text.to_lowercase();
    if registry.profiles.iter().any(|p| Some(p.id.as_str()) != own && p.label.to_lowercase() == lower) {
        return err("CONFLICT", format!("đã có hồ sơ tên {text}"));
    }
    Ok(text.into())
}

/// The paths of every profile there is, including one whose directories outlived its registry entry.
pub fn every(paths: &Paths) -> Vec<(Paths, String)> {
    let shared = paths.shared();
    let mut found: Vec<(String, String)> = load(&shared)
        .map(|r| r.profiles.into_iter().map(|p| (p.id, p.label)).collect())
        .unwrap_or_else(|_| vec![(DEFAULT_PROFILE.into(), DEFAULT_PROFILE.into())]);
    for base in [&shared.config, &shared.state] {
        for entry in fs::read_dir(base.join("profiles")).into_iter().flatten().flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if valid_profile(&id) && entry.path().is_dir() && !found.iter().any(|(known, _)| *known == id) {
                found.push((id.clone(), id));
            }
        }
    }
    found.into_iter().map(|(id, label)| (shared.for_profile(&id), label)).collect()
}

fn projects(paths: &Paths) -> usize {
    let entries = fs::read_dir(paths.config.join("projects")).into_iter().flatten().flatten();
    entries.filter(|e| e.path().extension().is_some_and(|x| x == "json")).count()
}

fn tunnel_running(paths: &Paths) -> bool {
    tunnel::status(paths)["running"] == true
}

fn under_way(paths: &Paths) -> Vec<(relay::Link, relay::Turn)> {
    relay::all(paths).into_iter().filter(relay::busy).filter_map(|l| l.turn.clone().map(|t| (l, t))).collect()
}

/// What this profile still lacks before a request can go to ChatGPT, in the order to do it.
fn next(paths: &Paths) -> Vec<String> {
    let mut steps = vec![];
    let window = browser::status(paths);
    if window["account"] != "free" || window["custom_mcp"].is_null() {
        steps.push(
            "ntl setup: tự đăng nhập ChatGPT Free trong cửa sổ riêng của hồ sơ này và xác nhận bằng --account, --custom-mcp"
                .into(),
        );
    }
    if !tunnel::configured(paths) {
        steps.push("ntl tunnel setup <tunnel_id>: tunnel và khóa riêng của tài khoản này".into());
    } else if !tunnel_running(paths) {
        steps.push("ntl tunnel start".into());
    }
    if projects(paths) == 0 {
        steps.push("ntl init --test 'id=lệnh' trong thư mục dự án".into());
    }
    if !relay::all(paths).iter().any(relay::Link::paired) {
        steps.push("ntl open --web --trial auto để ghép đoạn chat đầu tiên".into());
    }
    steps
}

fn list(shared: &Paths) -> Res<Value> {
    let registry = load(shared)?;
    let active = chosen(shared);
    let profiles: Vec<Value> = registry
        .profiles
        .iter()
        .map(|p| {
            let own = shared.for_profile(&p.id);
            let links = relay::all(&own);
            json!({"id": p.id, "label": p.label, "created_at": p.created_at, "active": p.id == active, "disabled": p.disabled,
                "login": browser::status(&own)["login"], "tunnel_configured": tunnel::configured(&own),
                "tunnel_running": tunnel_running(&own), "projects": projects(&own), "sessions": links.len(),
                "busy": links.iter().any(relay::busy)})
        })
        .collect();
    let (env_profile, note) = overridden(shared);
    Ok(json!({"active": active, "env_profile": env_profile, "note": note, "profiles": profiles}))
}

fn add(shared: &Paths, text: &str) -> Res<Value> {
    let _lock = lock(shared)?;
    let mut registry = load(shared)?;
    let label = label(&registry, text, None)?;
    let id = 'new_id: loop {
        let id = random_hex(4)?;
        if registry.profiles.iter().any(|p| p.id == id) {
            continue;
        }
        let own = shared.for_profile(&id);
        for dir in [&own.config, &own.state, &own.cache, &own.data] {
            match fs::symlink_metadata(dir) {
                Ok(_) => continue 'new_id,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(io(dir.display())(e)),
            }
        }
        break id;
    };
    shared.for_profile(&id).ensure()?;
    registry.profiles.push(Entry { id: id.clone(), label: label.clone(), created_at: now(), disabled: false });
    save(shared, &registry)?;
    Ok(json!({"id": id, "label": label, "next": format!("ntl profile use {id}")}))
}

/// Switches the saved choice. Stops what reaches the old account from outside, and starts nothing of the new one.
fn switch(shared: &Paths, key: &str, cancel_running: bool, keep_tunnel: bool, dry_run: bool) -> Res<Value> {
    let _lock = lock(shared)?;
    let registry = load(shared)?;
    let target = &registry.profiles[position(&registry, key)?];
    if target.disabled {
        return err("STATE", format!("hồ sơ {} đang tắt. Bật lại: ntl profile enable {}", target.label, target.id));
    }
    let previous = chosen(shared);
    let old = shared.for_profile(&previous);
    let moving = previous != target.id;
    let _resources = if moving && !dry_run {
        let lock = browser::resource_lock(&old)?;
        if browser::live_leases(&old)? != 0 {
            return err("BUSY", "hồ sơ hiện tại còn phiên quản lý tài nguyên. Thoát OpenCode của hồ sơ đó trước khi chuyển");
        }
        Some(lock)
    } else {
        None
    };
    let running = if moving { under_way(&old) } else { vec![] };
    if !running.is_empty() && !cancel_running && !dry_run {
        return err(
            "BUSY",
            "hồ sơ hiện tại còn yêu cầu đang chờ ChatGPT. Chờ nó xong, hoặc chạy lại với --cancel-running để hủy nó",
        );
    }
    let mut tunnel_stopped = false;
    let mut cancelled = 0;
    if moving && dry_run {
        tunnel_stopped = !keep_tunnel && tunnel_running(&old);
        cancelled = if cancel_running { running.len() } else { 0 };
    } else if moving {
        for (link, turn) in &running {
            web_host::stop_turn(&old, link, turn, Project::load_id(&old, &link.workspace_id).ok());
            cancelled += 1;
        }
        if relay::any_busy(&old) {
            return err("BUSY", "không hủy được hết yêu cầu đang chạy. Chưa chuyển hồ sơ, thử lại");
        }
        // Stopping also marks the tunnel as turned off by the user, so an OpenCode still open does not revive it.
        if !keep_tunnel && (tunnel::configured(&old) || tunnel_running(&old)) {
            tunnel_stopped = tunnel::stop(&old)?["stopped"] == true;
        }
        // A previous OpenCode or card stays bound to its original profile; old callbacks and proofs cannot be resumed.
        old.ensure()?;
        evidence::account_changed(&old)?;
        private_dir(&shared.config)?;
        atomic_write(&shared.config.join("active-profile"), target.id.as_bytes(), 0o600)?;
    }
    let blocked = (!running.is_empty() && !cancel_running).then_some("BUSY");
    Ok(json!({"active": if dry_run { &previous } else { &target.id }, "label": target.label, "previous": previous,
        "dry_run": dry_run, "busy": running.len(), "blocked": blocked, "cancelled": cancelled, "tunnel_stopped": tunnel_stopped,
        "next": next(&shared.for_profile(&target.id)), "note": overridden(shared).1}))
}

fn rename(shared: &Paths, key: &str, text: &str) -> Res<Value> {
    let _lock = lock(shared)?;
    let mut registry = load(shared)?;
    let at = position(&registry, key)?;
    let new = label(&registry, text, Some(&registry.profiles[at].id))?;
    registry.profiles[at].label.clone_from(&new);
    save(shared, &registry)?;
    Ok(json!({"id": registry.profiles[at].id, "label": new}))
}

fn set_disabled(shared: &Paths, key: &str, disabled: bool) -> Res<Value> {
    let _lock = lock(shared)?;
    let mut registry = load(shared)?;
    let at = position(&registry, key)?;
    let id = registry.profiles[at].id.clone();
    let mut tunnel_stopped = false;
    let _resources = if disabled && !registry.profiles[at].disabled {
        if id == chosen(shared) {
            return err("STATE", "không tắt được hồ sơ đang chọn. Chuyển trước: ntl profile use <hồ sơ khác>");
        }
        let own = shared.for_profile(&id);
        let lock = browser::binding_lock(&own)?;
        if tunnel::configured(&own) || tunnel_running(&own) {
            tunnel_stopped = tunnel::stop(&own)?["stopped"] == true;
        }
        evidence::account_changed(&own)?;
        Some(lock)
    } else {
        None
    };
    registry.profiles[at].disabled = disabled;
    save(shared, &registry)?;
    Ok(json!({"id": id, "label": registry.profiles[at].label, "disabled": disabled, "tunnel_stopped": tunnel_stopped}))
}

fn agreed(question: &str) -> Res<bool> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(false);
    }
    let mut out = std::io::stderr();
    write!(out, "{question}\nXóa? [y/N] ").map_err(io("stderr"))?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(io("stdin"))?;
    Ok(answer.trim().eq_ignore_ascii_case("y"))
}

fn remove(paths: &Paths, key: &str, yes: bool) -> Res<Value> {
    let shared = paths.shared();
    let _lock = lock(&shared)?;
    let mut registry = load(&shared)?;
    let at = position(&registry, key)?;
    let Entry { id, label, .. } = registry.profiles[at].clone();
    if id == DEFAULT_PROFILE {
        return err("POLICY", "không xóa được hồ sơ default. Gỡ cả ntl: ntl uninstall --purge");
    }
    if id == chosen(&shared) || id == paths.profile {
        return err("STATE", "hồ sơ này đang được dùng. Chuyển trước: ntl profile use <hồ sơ khác>");
    }
    let own = shared.for_profile(&id);
    if relay::any_busy(&own) {
        return err("BUSY", "hồ sơ này còn yêu cầu đang chờ ChatGPT. Chờ nó xong rồi chạy lại");
    }
    if browser::status(&own)["running"] == true {
        return err("STATE", format!("cửa sổ trình duyệt của hồ sơ này còn mở. Chạy: NTL_PROFILE={id} ntl browser close"));
    }
    let dirs: Vec<&PathBuf> =
        [&own.config, &own.state, &own.cache, &own.data].into_iter().filter(|d| fs::symlink_metadata(d).is_ok()).collect();
    let worktrees: Vec<PathBuf> =
        fs::read_dir(own.state.join("worktrees")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    let listed: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    let what = format!(
        "Xóa hồ sơ {label} ({id}): đăng nhập ChatGPT, khóa tunnel, phiên, {} dự án đã tin cậy, {} worktree (cả bản vá chưa \
         hợp nhất){}. Thư mục: {}",
        projects(&own),
        worktrees.len(),
        if tunnel_running(&own) { ", ngắt tunnel đang chạy" } else { "" },
        listed.join(", ")
    );
    if !yes && !agreed(&what)? {
        return err("NEEDS_CONFIRM", format!("{what}. Chưa xóa gì, thêm --yes để đồng ý"));
    }
    // Stops the tunnel and takes the key out of the keyring, while the configuration that says where it is still exists.
    tunnel::forget(&own)?;
    for tree in &worktrees {
        // Keeps the user's repository free of an entry for a directory that is gone.
        let _ = crate::util::git(tree, &["worktree", "remove", "--force", &tree.to_string_lossy()]);
    }
    for dir in &dirs {
        fs::remove_dir_all(dir).map_err(io(dir.display()))?;
    }
    registry.profiles.remove(at);
    save(&shared, &registry)?;
    Ok(json!({"removed": true, "id": id, "label": label, "deleted": listed}))
}

/// Configuration files of the default profile, the only one 0.5 had. Keys are not JSON and so are never among them.
fn config_files(config: &Path) -> Vec<PathBuf> {
    let json = |dir: PathBuf| {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
    };
    let mut files: Vec<PathBuf> = json(config.to_path_buf()).chain(json(config.join("projects"))).collect();
    files.sort();
    files
}

fn migrate(shared: &Paths, dry_run: bool) -> Res<Value> {
    let _lock = lock(shared)?;
    let registry = load(shared)?;
    let existed = registry_path(shared).exists();
    let backups = shared.state.join("backup");
    let earlier = fs::read_dir(&backups)
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path());
    let files = if earlier.is_some() { vec![] } else { config_files(&shared.config) };
    let mut backup = earlier;
    if !dry_run && !files.is_empty() {
        // Complete or absent: a half written backup must not count as the one backup.
        let partial = backups.join(format!(".{}", random_hex(6)?));
        private_dir(&backups)?;
        private_dir(&partial)?;
        private_dir(&partial.join("projects"))?;
        for file in &files {
            let name = file.strip_prefix(&shared.config).expect("listed below it");
            let bytes = fs::read(file).map_err(io(file.display()))?;
            atomic_write(&partial.join(name), &bytes, 0o600)?;
        }
        let done = backups.join(now().to_string());
        fs::rename(&partial, &done).map_err(io(done.display()))?;
        backup = Some(done);
    }
    if !dry_run && !existed {
        save(shared, &registry)?;
    }
    let report = tunnel::status(shared);
    Ok(json!({"dry_run": dry_run,
        "registry": if existed { "exists" } else if dry_run { "would_create" } else { "created" },
        "backup": backup, "backup_files": files.len(), "profiles": registry.profiles.len(), "projects": projects(shared),
        "sessions": relay::all(shared).len(), "login": browser::status(shared)["login"],
        "tunnel_configured": report["configured"], "key_store": report["key_store"]}))
}

pub fn run(paths: &Paths, _project: Res<Project>, command: Cmd) -> Res<Value> {
    let shared = paths.shared();
    match command {
        Cmd::List => list(&shared),
        Cmd::Add { label } => add(&shared, &label),
        Cmd::Use { profile, cancel_running, keep_tunnel, dry_run } => {
            switch(&shared, &profile, cancel_running, keep_tunnel, dry_run)
        }
        Cmd::Rename { profile, label } => rename(&shared, &profile, &label),
        Cmd::Disable { profile } => set_disabled(&shared, &profile, true),
        Cmd::Enable { profile } => set_disabled(&shared, &profile, false),
        Cmd::Remove { profile, yes } => remove(paths, &profile, yes),
        Cmd::Migrate { dry_run } => migrate(&shared, dry_run),
    }
}
