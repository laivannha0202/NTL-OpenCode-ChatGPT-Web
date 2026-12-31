//! Per-user install. Touches exactly three files, all recorded by hash; OpenCode's own config is never opened.
use crate::config::Paths;
use crate::util::{Res, atomic_write, err, io, private_dir, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const TUI: &str = include_str!("../plugin/ntl-web/tui.tsx");
const SERVER: &str = include_str!("../plugin/ntl-web/server.ts");
const PLACEHOLDER: &str = "__NTL_BIN__";

#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    files: BTreeMap<PathBuf, String>,
}

/// One install serves every account profile, so its record lives with the default one.
fn manifest_path(paths: &Paths) -> PathBuf {
    paths.shared().state.join("install.json")
}

fn load(paths: &Paths) -> Manifest {
    fs::read(manifest_path(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn plugin_dir(paths: &Paths) -> PathBuf {
    // OpenCode discovers package directories here on its own, so no config entry is needed.
    paths.opencode.join("plugins/ntl-web")
}

fn hash(path: &Path) -> Option<String> {
    fs::read(path).ok().map(|b| sha256(&b))
}

pub fn plugin_state(paths: &Paths) -> (&'static str, String) {
    let path = plugin_dir(paths).join("tui.tsx");
    match (load(paths).files.get(&path), hash(&path)) {
        (Some(want), Some(have)) if *want == have => {
            ("PASS", format!("đã cài tại {}. OpenCode có nạp được hay không: xem scripts/opencode_test.py", path.display()))
        }
        (_, Some(_)) => ("FAIL", format!("{} đã bị sửa hoặc không do ntl cài", path.display())),
        _ => ("BLOCKED", "chưa cài. Chạy: ntl install".into()),
    }
}

fn tui_source(bin: &Path) -> Res<Vec<u8>> {
    match bin.to_str().filter(|s| !s.contains(['"', '\\', '\n'])) {
        Some(text) => Ok(TUI.replace(PLACEHOLDER, text).into_bytes()),
        None => err("PATH", format!("đường dẫn có ký tự không hỗ trợ: {}", bin.display())),
    }
}

/// The plugin for ntl's own OpenCode profile, tied to the binary that is running now.
pub fn write_plugin(dir: &Path) -> Res<()> {
    let exe = std::env::current_exe().and_then(fs::canonicalize).map_err(io("current_exe"))?;
    private_dir(dir)?;
    atomic_write(&dir.join("tui.tsx"), &tui_source(&exe)?, 0o600)?;
    atomic_write(&dir.join("server.ts"), SERVER.as_bytes(), 0o600)
}

pub fn install(paths: &Paths, dry_run: bool) -> Res<Value> {
    let bin = paths.home.join(".local/bin/ntl");
    let exe = std::env::current_exe().and_then(fs::canonicalize).map_err(io("current_exe"))?;
    let exe_bytes = fs::read(&exe).map_err(io(exe.display()))?;
    let tui = tui_source(&bin)?;
    let mut manifest = load(paths);
    let wanted = [
        (bin.clone(), exe_bytes, 0o755),
        (plugin_dir(paths).join("tui.tsx"), tui, 0o644),
        (plugin_dir(paths).join("server.ts"), SERVER.into(), 0o644),
    ];
    let mut actions = vec![];
    // Check everything before changing anything.
    for (path, bytes, _) in &wanted {
        let have = hash(path);
        actions.push(match have {
            None if path.is_symlink() => return err("CONFLICT", format!("{} là symlink hỏng, không ghi đè", path.display())),
            None => json!({"path": path, "action": "create"}),
            Some(h) if h == sha256(bytes) => json!({"path": path, "action": "unchanged"}),
            Some(h) if manifest.files.get(path) == Some(&h) => json!({"path": path, "action": "update"}),
            Some(_) => return err("CONFLICT", format!("{} không do ntl cài hoặc đã bị sửa, không ghi đè", path.display())),
        });
    }
    if !dry_run {
        private_dir(&paths.shared().state)?;
        for ((path, bytes, mode), action) in wanted.iter().zip(&actions) {
            if action["action"] != "unchanged" {
                let dir = path.parent().expect("absolute path");
                fs::create_dir_all(dir).map_err(io(dir.display()))?;
                atomic_write(path, bytes, *mode)?;
            }
            manifest.files.insert(path.clone(), sha256(bytes));
            atomic_write(&manifest_path(paths), &serde_json::to_vec_pretty(&manifest).expect("serializable"), 0o600)?;
        }
    }
    Ok(
        json!({"dry_run": dry_run, "files": actions, "next": "mở lại OpenCode, nếu chưa thấy /ntl thì chạy: opencode service restart"}),
    )
}

/// Removes only files whose bytes are still ours. `purge` also removes state, config and task worktrees.
pub fn uninstall(paths: &Paths, dry_run: bool, purge: bool) -> Res<Value> {
    let paths = &paths.shared();
    let profiles = crate::profile::every(paths);
    let mut listed = vec![];
    for (own, label) in &profiles {
        let running = crate::tunnel::status(own)["running"] == true;
        listed.push(json!({"id": own.profile, "label": label, "tunnel_running": running}));
    }
    if !dry_run {
        // Before anything goes: a tunnel would keep serving an ntl that is being removed.
        for (own, _) in &profiles {
            if purge {
                // Takes a key out of the keyring while the configuration that says it is there still exists.
                crate::tunnel::forget(own)?;
            } else if crate::tunnel::configured(own) {
                crate::tunnel::stop(own)?;
            }
        }
    }
    let mut manifest = load(paths);
    let mut actions = vec![];
    for (path, want) in manifest.files.clone() {
        let action = match hash(&path) {
            None => "missing",
            Some(have) if have == want => "remove",
            Some(_) => "keep_modified",
        };
        actions.push(json!({"path": path, "action": action}));
        if !dry_run {
            if action == "remove" {
                fs::remove_file(&path).map_err(io(path.display()))?;
                if path.parent().is_some_and(|d| d.ends_with("ntl-web")) {
                    // Fails harmlessly when the user keeps other files there.
                    let _ = fs::remove_dir(path.parent().expect("checked"));
                }
            }
            if action != "keep_modified" {
                manifest.files.remove(&path);
            }
        }
    }
    if !dry_run {
        private_dir(&paths.state)?;
        atomic_write(&manifest_path(paths), &serde_json::to_vec_pretty(&manifest).expect("serializable"), 0o600)?;
    }
    if purge {
        let worktrees = profiles.iter().flat_map(|(own, _)| fs::read_dir(own.state.join("worktrees")).into_iter().flatten());
        for entry in worktrees.flatten() {
            actions.push(json!({"path": entry.path(), "action": "remove_worktree"}));
            if !dry_run {
                // Any worktree can remove itself through its own .git link; the user's repository keeps no stale entry.
                let _ = crate::util::git(&entry.path(), &["worktree", "remove", "--force", &entry.path().to_string_lossy()]);
            }
        }
        for dir in [&paths.state, &paths.config, &paths.cache] {
            actions.push(json!({"path": dir, "action": "remove_dir"}));
            if !dry_run {
                fs::remove_dir_all(dir).map_err(io(dir.display()))?;
            }
        }
    }
    // A ChatGPT sign-in is never removed as a side effect; `ntl browser forget` does that.
    let mut kept = if purge { vec![] } else { vec![paths.state.clone(), paths.config.clone()] };
    kept.extend(profiles.iter().map(|(own, _)| crate::browser::profile(own)).filter(|p| p.exists()));
    Ok(json!({"dry_run": dry_run, "purge": purge, "profiles": listed, "files": actions, "kept": kept}))
}
