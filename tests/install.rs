mod common;

use common::{Env, Out, parse, sha};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn isolated() -> Env {
    let env = Env::new();
    fs::set_permissions(&env.dir, fs::Permissions::from_mode(0o700)).unwrap();
    env
}

fn directories(path: &Path) {
    fs::DirBuilder::new().mode(0o700).recursive(true).create(path).unwrap();
}

fn write_record(path: &Path, value: &str) {
    fs::write(path, value).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn version_root(env: &Env) -> PathBuf {
    env.dir.join("home/.local/share/ntl-versions")
}

fn staged(env: &Env, version: &str, exe: &Path) -> Value {
    let dir = version_root(env).join(version);
    directories(&dir);
    fs::copy(exe, dir.join("ntl")).unwrap();
    fs::set_permissions(dir.join("ntl"), fs::Permissions::from_mode(0o755)).unwrap();
    let receipt = json!({"binary_sha256": sha(&fs::read(exe).unwrap()), "package_sha256": "a".repeat(64)});
    write_record(&dir.join("STAGED.json"), &receipt.to_string());
    write_record(&dir.join("BUILD.json"), &json!({"version": version}).to_string());
    receipt
}

fn script(env: &Env, path: &Path, args: &[&str]) -> Command {
    let reference = env.command(&[]);
    let mut cmd = Command::new("/usr/bin/python3");
    cmd.arg("-I")
        .arg(path)
        .arg("--json")
        .args(args)
        .current_dir(&env.repo)
        .envs(reference.get_envs().filter_map(|(k, v)| v.map(|v| (k, v))));
    cmd
}

fn success(out: Out) -> Value {
    assert_eq!(out.code, 0, "{}", out.json);
    out.json
}

#[test]
fn fix_01_script_and_cli_use_one_dry_run_lock_and_manifest() {
    let env = isolated();
    let version = env!("CARGO_PKG_VERSION");
    staged(&env, version, Path::new(env!("CARGO_BIN_EXE_ntl")));
    let versions = version_root(&env);
    symlink(version, versions.join("current")).unwrap();
    let packaged = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/user-install.py");
    let bin = env.dir.join("home/.local/bin/ntl");
    let manager = versions.join("user-install.py");
    let dry = success(env.ntl(&["install", "--dry-run"]));
    assert_eq!(dry, success(parse(script(&env, &packaged, &["install", "--dry-run"]).output().unwrap())));
    assert!(!bin.exists() && !manager.exists() && !env.dir.join("state").exists());

    let child = script(&env, &packaged, &["install"]).stdout(Stdio::piped()).spawn().unwrap();
    let first = success(env.ntl(&["install"]));
    let second = success(parse(child.wait_with_output().unwrap()));
    assert!(first["files"].as_array().unwrap().iter().all(|f| f["action"] == first["files"][0]["action"]));
    assert!(second["files"].as_array().unwrap().iter().all(|f| f["action"] == second["files"][0]["action"]));
    assert_ne!(first["files"][0]["action"], second["files"][0]["action"]);
    assert!(fs::read_to_string(&bin).unwrap().contains("current/ntl"));
    let again = success(env.ntl(&["install"]));
    assert!(again["files"].as_array().unwrap().iter().all(|f| f["action"] == "unchanged"));
    assert_eq!(fs::read_dir(env.dir.join("state/ntl")).unwrap().count(), 1);
    let record: Value = serde_json::from_slice(&fs::read(env.dir.join("state/ntl/install.json")).unwrap()).unwrap();
    assert!(record.get("files").is_none()); // The old installer must not claim the new launcher.

    let other = env.dir.join("other-bin");
    directories(&other);
    symlink("/bin/true", other.join("ntl")).unwrap();
    let shadowed = success(parse(env.command(&["install", "--dry-run"]).env("PATH", &other).output().unwrap()));
    assert!(shadowed["path_warning"].as_str().unwrap().contains(other.to_str().unwrap()));
    let oc = bin.with_file_name("ntl-oc");
    fs::write(&oc, "user edit").unwrap();
    assert_eq!(
        success(env.ntl(&["uninstall", "--dry-run"])),
        success(parse(script(&env, &manager, &["remove", "--dry-run"]).output().unwrap()))
    );
    assert_eq!(success(parse(script(&env, &manager, &["remove"]).output().unwrap()))["status"], "KEEP_MODIFIED");
    assert!(!bin.exists() && !manager.exists());
    assert!(!env.dir.join("config/opencode/plugins/ntl-web").exists());
    assert_eq!(success(env.ntl(&["uninstall"]))["status"], "KEEP_MODIFIED");
    assert_eq!(fs::read_to_string(oc).unwrap(), "user edit");
}

#[test]
fn fix_01_standalone_migration_checks_stage_and_rolls_back_all_changes() {
    for version in ["0.6.2", "0.6.3"] {
        let env = isolated();
        let versions = version_root(&env);
        staged(&env, "9.0.0", Path::new("/bin/true"));
        symlink("9.0.0", versions.join("current")).unwrap();
        let bin = env.dir.join("home/.local/bin/ntl");
        directories(bin.parent().unwrap());
        // A standalone ELF larger than the old Python reader's entire 1 MiB allowance.
        let mut old = fs::read("/bin/true").unwrap();
        old.resize(2 << 20, 0x31);
        fs::write(&bin, &old).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let record = env.dir.join("state/ntl/install.json");
        directories(record.parent().unwrap());
        let previous = json!({"files": { (bin.to_str().unwrap()): sha(&old) }}).to_string();
        write_record(&record, &previous);
        assert_eq!(env.ntl(&["install"]).json["error"], "CONFLICT");
        assert_eq!(fs::read(&bin).unwrap(), old);
        let receipt = staged(&env, version, &bin);
        let backup =
            versions.join("standalone-backups").join(version).join(receipt["binary_sha256"].as_str().unwrap()).join("ntl");
        let plan = success(env.ntl(&["install", "--dry-run"]));
        assert_eq!(plan["backup"].as_str(), backup.to_str());
        assert!(!backup.exists());

        let failed = parse(env.command(&["install"]).env("NTL_BROKEN", "install-after-manifest").output().unwrap());
        assert_eq!(failed.json["error"], "IO", "{}", failed.json);
        assert_eq!(fs::read(&bin).unwrap(), old);
        assert_eq!(fs::read_to_string(&record).unwrap(), previous);
        assert!(!backup.exists() && !env.dir.join("config/opencode/plugins/ntl-web/tui.tsx").exists());

        success(env.ntl(&["install"]));
        assert_eq!(fs::read(backup).unwrap(), old);
        assert!(fs::read_to_string(&bin).unwrap().contains("current/ntl"));
        fs::remove_file(versions.join("current")).unwrap();
        assert_eq!(env.ntl(&["install"]).json["error"], "CONFLICT");
        assert!(fs::read_to_string(&bin).unwrap().contains("current/ntl"));
    }
}

#[test]
fn fix_01_reject_unsafe_targets_and_preserve_legacy_config_record() {
    let env = isolated();
    let versions = version_root(&env);
    staged(&env, "9.0.0", Path::new("/bin/true"));
    symlink("9.0.0", versions.join("current")).unwrap();
    let bin = env.dir.join("home/.local/bin/ntl");
    directories(bin.parent().unwrap());
    let foreign = env.dir.join("foreign");
    fs::write(&foreign, "untouched").unwrap();
    symlink(&foreign, &bin).unwrap();
    assert_eq!(env.ntl(&["install"]).json["error"], "CONFLICT");
    fs::remove_file(&bin).unwrap();
    fs::hard_link(&foreign, &bin).unwrap();
    assert_eq!(env.ntl(&["install"]).json["error"], "CONFLICT");
    fs::remove_file(&bin).unwrap();
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "untouched");

    let assets = env.dir.join("data/applications");
    directories(assets.parent().unwrap());
    symlink(&env.repo, &assets).unwrap();
    assert_eq!(env.ntl(&["install"]).json["error"], "CONFLICT");
    fs::remove_file(&assets).unwrap();
    assert!(!bin.exists());
    let launcher = b"#!/bin/sh\nexec \"$HOME/.local/share/ntl-versions/current/ntl\" \"$@\"\n";
    fs::write(&bin, launcher).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let legacy = env.dir.join("state/ntl-launcher/ownership.json");
    let update = json!({"path": "saved separately", "old": "notify"});
    write_record(&legacy, &json!({"files": { (bin.to_str().unwrap()): sha(launcher) }, "update": update}).to_string());
    success(env.ntl(&["install"]));
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(legacy).unwrap()).unwrap(), json!({"update": update}));
    fs::remove_file(&bin).unwrap();
    symlink(&foreign, &bin).unwrap();
    assert_eq!(success(env.ntl(&["uninstall"]))["status"], "KEEP_MODIFIED");
    assert_eq!(fs::read_link(bin).unwrap(), foreign);
}
