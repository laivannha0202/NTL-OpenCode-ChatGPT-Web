//! `ntl update` against small hand-made packages whose `ntl` is a shell script, signed with throwaway keys.
mod common;
use common::{Env, Out, sha};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct Pkg<'a> {
    version: &'static str,
    target: &'static str,
    glibc: &'static str,
    /// Extra shell run first by the fake `ntl`.
    script: &'a str,
}

const PKG: Pkg = Pkg { version: "9.0.0", target: "x86_64-unknown-linux-gnu", glibc: "GLIBC_2.17", script: "" };

fn run(program: &str, args: &[&str]) {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn s(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// The top directory of a package, ready for more members before `pack`.
fn tree(env: &Env, pkg: &Pkg) -> PathBuf {
    let top = env.dir.join(format!("src-{}/ntl-{}-linux-x86_64", pkg.version, pkg.version));
    fs::create_dir_all(&top).unwrap();
    let ntl = format!(
        "#!/bin/sh\n{}\n[ \"$1\" = --version ] && echo 'ntl {}'\n[ -e \"$XDG_CONFIG_HOME/ntl/tunnel.key\" ] && exit 9\nexit 0\n",
        pkg.script, pkg.version
    );
    fs::write(top.join("ntl"), ntl).unwrap();
    fs::set_permissions(top.join("ntl"), fs::Permissions::from_mode(0o755)).unwrap();
    let build =
        json!({"name": "ntl", "version": pkg.version, "commit": "abc", "target": pkg.target, "requires_glibc": pkg.glibc});
    fs::write(top.join("BUILD.json"), build.to_string()).unwrap();
    let log = format!("# Changelog\n\n## {}\n\n- mới\n\n## 0.1.0\n\n- cũ\n", pkg.version);
    fs::write(top.join("CHANGELOG.md"), log).unwrap();
    top
}

/// Each package gets its own folder with its `SHA256SUMS`.
fn pack(env: &Env, top: &Path, label: &str) -> PathBuf {
    let dir = env.dir.join(format!("out-{label}"));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ntl.tar.gz");
    run("tar", &["-C", s(top.parent().unwrap()), "-czf", s(&file), s(Path::new(top.file_name().unwrap()))]);
    sums(&file);
    file
}

fn sums(file: &Path) {
    fs::write(file.with_file_name("SHA256SUMS"), format!("{}  ntl.tar.gz\n", sha(&fs::read(file).unwrap()))).unwrap();
}

fn make(env: &Env, pkg: &Pkg) -> PathBuf {
    pack(env, &tree(env, pkg), pkg.version)
}

fn key(env: &Env, name: &str) -> PathBuf {
    let path = env.dir.join(name);
    run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-f", s(&path)]);
    path
}

fn sign(key: &Path, file: &Path) {
    let _ = fs::remove_file(file.with_extension("gz.sig"));
    run("ssh-keygen", &["-q", "-Y", "sign", "-n", "ntl-release", "-f", s(key), s(file)]);
}

fn versions(env: &Env) -> PathBuf {
    env.dir.join("home/.local/share/ntl-versions")
}

fn update(env: &Env, args: &[&str]) -> Out {
    env.ntl(&[&["update"], args].concat())
}

fn ok(env: &Env, args: &[&str]) -> Value {
    let out = update(env, args);
    assert_eq!(out.code, 0, "{args:?}: {}", out.json);
    out.json
}

fn refused(env: &Env, args: &[&str], code: &str) -> String {
    let out = update(env, args);
    assert_eq!(out.json["error"], code, "{args:?}: {}", out.json);
    out.json["message"].as_str().unwrap().to_string()
}

/// Nothing but the named entries: no half-staged directory survives a refusal.
fn entries(env: &Env) -> Vec<String> {
    let mut all: Vec<String> =
        fs::read_dir(versions(env)).into_iter().flatten().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    all.sort();
    all
}

#[test]
fn signed_package_is_checked_and_staged() {
    let env = Env::new();
    let (good, other) = (key(&env, "good"), key(&env, "other"));
    let file = make(&env, &PKG);
    let path = s(&file);

    let report = ok(&env, &["check", path]);
    assert_eq!((&report["signature"], &report["checksum"]), (&json!("MISSING"), &json!("MATCH")));
    sign(&good, &file);
    assert_eq!(ok(&env, &["check", path])["signature"], "NO_TRUSTED_KEY");
    refused(&env, &["stage", path], "NEEDS_CONFIRM");

    assert!(refused(&env, &["trust", s(&good)], "SECRET").contains("khóa riêng"));
    let trusted = ok(&env, &["trust", s(&good.with_extension("pub"))]);
    assert!(trusted["fingerprint"].as_str().unwrap().starts_with("SHA256:"));
    refused(&env, &["trust", s(&other.with_extension("pub"))], "NEEDS_CONFIRM");

    let report = ok(&env, &["check", path]);
    assert_eq!(report["signature"], "VALID");
    assert_eq!(report["signer"], trusted["fingerprint"]);
    assert_eq!(report["version"], "9.0.0");
    assert!(report["changelog"].as_str().unwrap().contains("mới"));
    assert!(!report["changelog"].as_str().unwrap().contains("cũ"));
    assert!(entries(&env).is_empty(), "check changes nothing");

    let done = ok(&env, &["stage", path]);
    assert_eq!((&done["status"], &done["migration"]), (&json!("STAGED"), &json!("PASS")));
    assert_eq!(ok(&env, &["stage", path])["status"], "UNCHANGED");
    let list = ok(&env, &["list"]);
    assert_eq!(list["versions"][0]["sha256"], sha(&fs::read(versions(&env).join("9.0.0/ntl")).unwrap()));
    assert_eq!(list["current"], Value::Null);
    assert_eq!(entries(&env), ["9.0.0"]);

    // The same version with other bytes never replaces what is there.
    let again = pack(&env, &tree(&env, &Pkg { script: "# khác", ..PKG }), "again");
    sign(&good, &again);
    refused(&env, &["stage", s(&again)], "CONFLICT");
}

#[test]
fn bad_checksum_signature_and_platform_are_refused() {
    let env = Env::new();
    let (good, other) = (key(&env, "good"), key(&env, "other"));
    ok(&env, &["trust", s(&good.with_extension("pub"))]);
    let file = make(&env, &PKG);
    let path = s(&file);

    sign(&other, &file);
    assert_eq!(ok(&env, &["check", path])["signature"], "INVALID");
    refused(&env, &["stage", path], "UNAUTHORIZED");
    refused(&env, &["stage", path, "--unsigned"], "UNAUTHORIZED");

    sign(&good, &file);
    fs::write(file.with_file_name("SHA256SUMS"), format!("{}  ntl.tar.gz\n", "0".repeat(64))).unwrap();
    assert_eq!(ok(&env, &["check", path])["checksum"], "MISMATCH");
    refused(&env, &["stage", path], "CONFLICT");

    // Damaged after signing.
    let bytes = fs::read(&file).unwrap();
    fs::write(&file, &bytes[..bytes.len() / 2]).unwrap();
    refused(&env, &["stage", path, "--unsigned"], "SCHEMA");

    for (label, pkg) in
        [("arch", Pkg { target: "aarch64-unknown-linux-gnu", ..PKG }), ("glibc", Pkg { glibc: "GLIBC_99.1", ..PKG })]
    {
        let file = pack(&env, &tree(&env, &pkg), label);
        let report = ok(&env, &["check", s(&file)]);
        assert_eq!(report[format!("{label}_ok")], false);
        refused(&env, &["stage", s(&file), "--unsigned"], "BLOCKED");
    }

    // A binary that is not the version the package claims, and one whose migration fails.
    let lies = pack(&env, &tree(&env, &Pkg { version: "9.1.0", script: "echo 'ntl 1.0.0'; exit 0", ..PKG }), "lies");
    refused(&env, &["stage", s(&lies), "--unsigned"], "SCHEMA");
    let script = "[ \"$2\" = profile ] && exit 1";
    let breaks = pack(&env, &tree(&env, &Pkg { version: "9.2.0", script, ..PKG }), "breaks");
    refused(&env, &["stage", s(&breaks), "--unsigned"], "BLOCKED");
    assert!(entries(&env).is_empty(), "{:?}", entries(&env));
}

#[test]
fn archives_that_reach_outside_are_refused() {
    let env = Env::new();
    let top = tree(&env, &PKG);
    let src = top.parent().unwrap();
    let name = s(Path::new(top.file_name().unwrap())).to_string();
    fs::write(src.join("stray"), "x").unwrap();
    fs::write(env.dir.join("outside"), "x").unwrap();
    let out = env.dir.join("bad");
    fs::create_dir(&out).unwrap();
    let bad = |label: &str, members: &[&str]| {
        let file = out.join(format!("{label}.tar.gz"));
        run("tar", &[&["-C", s(src), "-Pczf", s(&file), &name], members].concat());
        for command in [&["check"][..], &["stage", "--unsigned"]] {
            refused(&env, &[command, &[s(&file)]].concat(), "PATH");
        }
    };
    bad("parent", &[&format!("{name}/../stray")]);
    bad("absolute", &[s(&env.dir.join("outside"))]);
    bad("two-tops", &["stray"]);
    symlink("/etc/passwd", top.join("link")).unwrap();
    bad("symlink", &[]);
    fs::remove_file(top.join("link")).unwrap();
    fs::hard_link(top.join("ntl"), top.join("hard")).unwrap();
    bad("hardlink", &[]);
    fs::remove_file(top.join("hard")).unwrap();
    run("mkfifo", &[s(&top.join("pipe"))]);
    bad("fifo", &[]);
    assert!(entries(&env).is_empty());
}

#[test]
fn interrupted_stage_leaves_the_old_version_and_is_cleaned_up() {
    let env = Env::new();
    ok(&env, &["stage", s(&make(&env, &PKG)), "--unsigned"]);
    ok(&env, &["activate", "9.0.0", "--yes"]);
    let next = make(&env, &Pkg { version: "9.1.0", ..PKG });
    let status = env.command(&["update", "stage", s(&next), "--unsigned"]).env("NTL_FAULT", "before-stage-rename").status();
    assert_eq!(status.unwrap().code(), Some(86));
    assert!(entries(&env).iter().any(|e| e.starts_with(".stage-")));
    assert_eq!(ok(&env, &["list"])["versions"].as_array().unwrap().len(), 1);
    run(s(&versions(&env).join("current/ntl")), &["--version"]);

    ok(&env, &["stage", s(&next), "--unsigned"]);
    assert_eq!(entries(&env).iter().filter(|e| e.starts_with('.')).count(), 0, "{:?}", entries(&env));
}

#[test]
fn activate_rollback_remove_keep_data_and_never_copy_keys() {
    let env = Env::new();
    // A version put there by hand, as 0.5.x left it.
    let old = versions(&env).join("0.5.2");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("ntl"), "#!/bin/sh\n").unwrap();
    symlink("0.5.2", versions(&env).join("current")).unwrap();
    let config = env.dir.join("config/ntl");
    for dir in ["", "profiles/0123abcd", "projects"] {
        fs::create_dir_all(config.join(dir)).unwrap();
    }
    let secret = "sk-test-SECRET-KEY-000000000000";
    for (file, text) in [
        ("tunnel.key", secret),
        ("profiles/0123abcd/tunnel.key", secret),
        ("settings.json", "{}"),
        ("profiles/0123abcd/tunnel.json", "{}"),
        ("projects/aaaa.json", "{}"),
    ] {
        fs::write(config.join(file), text).unwrap();
    }
    // The fake binary refuses to run its migration if a key was copied along.
    ok(&env, &["stage", s(&make(&env, &PKG)), "--unsigned"]);

    refused(&env, &["activate", "9.0.0"], "NEEDS_CONFIRM");
    refused(&env, &["activate", "../9.0.0", "--yes"], "STATE");
    refused(&env, &["rollback", "--yes"], "STATE");
    for marker in ["relay/aaaaaaaaaaaaaaaa/handover.json", "tasks/t/take-backup/intent.json"] {
        let path = env.dir.join("state/ntl").join(marker);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{").unwrap();
        refused(&env, &["activate", "9.0.0", "--yes"], "BUSY");
        assert_eq!(fs::read_link(versions(&env).join("current")).unwrap(), Path::new("0.5.2"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{");
        fs::remove_file(path).unwrap();
    }
    let done = ok(&env, &["activate", "9.0.0", "--yes"]);
    assert_eq!(done["previous"], "0.5.2");
    assert_eq!(fs::read_link(versions(&env).join("current")).unwrap(), Path::new("9.0.0"));
    assert!(done["command"].as_str().unwrap().ends_with("ntl-versions/current/ntl"));
    let backup = PathBuf::from(done["backup"].as_str().unwrap());
    for file in ["settings.json", "profiles/0123abcd/tunnel.json", "projects/aaaa.json"] {
        assert!(backup.join(file).is_file(), "{file}");
    }
    assert!(!backup.join("tunnel.key").exists() && !backup.join("profiles/0123abcd/tunnel.key").exists());
    assert!(!env.dir.join("home/.local/bin/ntl").exists(), "the installed ntl is not ours to touch");

    refused(&env, &["remove", "9.0.0"], "STATE");
    assert_eq!(ok(&env, &["rollback", "--yes"])["current"], "0.5.2");
    assert_eq!(fs::read_to_string(config.join("tunnel.key")).unwrap(), secret);
    ok(&env, &["remove", "9.0.0"]);
    assert!(!versions(&env).join("9.0.0").exists());
    refused(&env, &["rollback", "--yes"], "STATE");
}

#[test]
fn a_request_under_way_in_any_profile_blocks_switching() {
    let env = Env::new();
    ok(&env, &["stage", s(&make(&env, &PKG)), "--unsigned"]);
    let link = env.dir.join("state/ntl/profiles/0123abcd/relay/0123456789abcdef");
    fs::create_dir_all(&link).unwrap();
    let turn = json!({"id": "t", "key": "k", "state": "SENT", "text": null, "token_sha256": "", "task_id": "x",
        "deadline": u32::MAX, "answer": null, "answer_sha256": null});
    let body = json!({"schema_version": 1, "link_id": "0123456789abcdef", "workspace_id": "w", "session": "s", "mode": "auto",
        "created_at": 1, "account_epoch": "", "code_sha256": "", "card": null, "turn": turn});
    fs::write(link.join("link.json"), body.to_string()).unwrap();
    refused(&env, &["activate", "9.0.0", "--yes"], "BUSY");
    assert!(!versions(&env).join("current").exists());
    fs::remove_file(link.join("link.json")).unwrap();
    ok(&env, &["activate", "9.0.0", "--yes"]);
}

struct Feed<'a> {
    env: &'a Env,
    source: PathBuf,
    signer: PathBuf,
    jail: PathBuf,
}

impl<'a> Feed<'a> {
    fn new(env: &'a Env) -> Self {
        ok(env, &["stage", s(&make(env, &PKG)), "--unsigned"]);
        ok(env, &["activate", PKG.version, "--yes"]);
        let source = env.dir.join("feed");
        fs::create_dir(&source).unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o700)).unwrap();
        let signer = key(env, "publisher");
        ok(env, &["trust", s(&signer.with_extension("pub"))]);
        ok(env, &["feed", s(&source)]);
        let jail = env.dir.join("fixture-jail");
        // Only test builds accept this shim. It executes the synthetic package below in a disposable HOME.
        fs::write(
            &jail,
            r#"#!/bin/sh
while [ "$1" != "--" ]; do
    if [ "$1" = "--ro-bind" ] && [ "$3" = /ntl ]; then binary=$2; fi
    if [ "$1" = "--bind" ] && [ "$3" = /home/probe ]; then home=$2; fi
    shift
done
shift 2
cd "$home" && HOME="$home" XDG_CONFIG_HOME="$home/config" exec "$binary" "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&jail, fs::Permissions::from_mode(0o700)).unwrap();
        Self { env, source, signer, jail }
    }

    fn publish(&self, version: &'static str, target: &'static str, glibc: &'static str, extra: &str) -> Value {
        let schema = br#"{"fixture_schema":1}"#;
        let mut contract = ok(self.env, &["contract"]);
        contract["schema_sha256"] = json!(sha(schema));
        let preamble = format!(
            r#"
{extra}
case "$*" in
  "--json update contract") echo '{}'; exit 0;;
  "--json opencode-check") echo '{{"status":"READY"}}'; exit 0;;
esac
"#,
            contract
        );
        let top = tree(self.env, &Pkg { version, target, glibc, script: &preamble });
        fs::create_dir_all(top.join("schema")).unwrap();
        fs::write(top.join("schema/response.v1.schema.json"), schema).unwrap();
        let archive = pack(self.env, &top, version);
        let bytes = fs::read(archive).unwrap();
        let hash = sha(&bytes);
        let artifact = format!("ntl-{version}-{hash}.tar.gz");
        fs::write(self.source.join(&artifact), &bytes).unwrap();
        let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let manifest = json!({"format":1, "channel":"stable", "issued_at":at, "expires_at":at+2*86_400,
            "version":version, "target":target, "requires_glibc":glibc, "artifact":artifact,
            "size":bytes.len(), "sha256":hash, "contract":contract});
        self.manifest(&manifest, &self.signer);
        manifest
    }

    fn manifest(&self, manifest: &Value, signer: &Path) {
        let path = self.source.join("stable.json");
        fs::write(&path, manifest.to_string()).unwrap();
        fs::remove_file(self.source.join("stable.json.sig")).ok();
        sign(signer, &path);
    }

    fn command(&self, action: &str) -> Command {
        let mut command = self.env.command(&["update", action]);
        command.env("NTL_TEST_UPDATE_JAIL", &self.jail);
        command
    }

    fn tick(&self) -> Value {
        let out = common::parse(self.command("tick").output().unwrap());
        assert_eq!(out.code, 0, "{}", out.json);
        out.json
    }

    fn active(&self) -> PathBuf {
        fs::read_link(versions(self.env).join("current")).unwrap()
    }

    fn artifact(&self, manifest: &Value) -> PathBuf {
        self.source.join(manifest["artifact"].as_str().unwrap())
    }
}

fn stdout(out: Output) -> String {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn u05_signed_tick_switches_only_when_on_and_unpinned() {
    let env = Env::new();
    let feed = Feed::new(&env);
    let candidate = feed.publish("9.1.0", PKG.target, PKG.glibc, "");
    assert_eq!(feed.tick()["status"], "AUTO_OFF");
    assert_eq!(feed.active(), Path::new("9.0.0"));
    ok(&env, &["auto", "on"]);
    ok(&env, &["pin"]);
    assert_eq!(feed.tick()["status"], "PINNED");
    ok(&env, &["pin", "--clear"]);
    assert_eq!(feed.tick()["status"], "SWITCHED");
    let active = versions(&env).join("current");
    assert_eq!(stdout(Command::new(active.join("ntl")).arg("--version").output().unwrap()).trim(), "ntl 9.1.0");
    let installed: Value =
        serde_json::from_str(&stdout(Command::new(active.join("ntl")).args(["--json", "update", "contract"]).output().unwrap()))
            .unwrap();
    assert_eq!(installed, candidate["contract"]);
    assert_eq!(sha(&fs::read(active.join("schema/response.v1.schema.json")).unwrap()), installed["schema_sha256"]);
    assert_eq!(ok(&env, &["status"])["status"], "AUTO_ACTIVE");
    assert_eq!(feed.tick()["status"], "NOT_DUE");
    fs::write(env.dir.join("clock"), "86401").unwrap();
    assert_eq!(feed.tick()["status"], "CURRENT");
    assert_eq!(ok(&env, &["rollback", "--yes"])["current"], "9.0.0");
    assert_eq!(feed.tick()["status"], "PINNED");
}

#[test]
fn u06_feed_rejects_bad_origin_content_and_replay() {
    let env = Env::new();
    let writable = env.dir.join("shared");
    fs::create_dir(&writable).unwrap();
    fs::set_permissions(&writable, fs::Permissions::from_mode(0o777)).unwrap();
    refused(&env, &["feed", s(&writable)], "PATH");
    assert_eq!(ok(&env, &["check"])["status"], "NO_TRUSTED_FEED");
    let feed = Feed::new(&env);
    let manifest = feed.publish("9.1.0", PKG.target, PKG.glibc, "");
    feed.manifest(&manifest, &key(&env, "foreign"));
    refused(&env, &["check"], "UNAUTHORIZED");
    let mut expired = manifest.clone();
    expired["issued_at"] = json!(1);
    expired["expires_at"] = json!(2);
    feed.manifest(&expired, &feed.signer);
    refused(&env, &["check"], "EXPIRED");
    feed.manifest(&manifest, &feed.signer);
    let artifact = feed.artifact(&manifest);
    let original = fs::read(&artifact).unwrap();
    let mut changed = original.clone();
    changed[0] ^= 1;
    fs::write(&artifact, &changed).unwrap();
    refused(&env, &["check"], "UNAUTHORIZED");
    fs::remove_file(&artifact).unwrap();
    refused(&env, &["check"], "IO");
    symlink("/dev/zero", &artifact).unwrap();
    refused(&env, &["check"], "IO");
    fs::remove_file(&artifact).unwrap();

    let broken = b"signed but not an archive";
    let mut invalid = manifest.clone();
    let hash = sha(broken);
    invalid["sha256"] = json!(hash);
    invalid["artifact"] = json!(format!("ntl-9.1.0-{hash}.tar.gz"));
    invalid["size"] = json!(broken.len());
    fs::write(feed.artifact(&invalid), broken).unwrap();
    feed.manifest(&invalid, &feed.signer);
    refused(&env, &["check"], "SCHEMA");
    feed.publish("9.2.0", "aarch64-unknown-linux-gnu", PKG.glibc, "");
    refused(&env, &["check"], "INCOMPATIBLE");
    feed.publish("9.3.0", PKG.target, "GLIBC_99.0", "");
    refused(&env, &["check"], "INCOMPATIBLE");
    feed.publish("8.9.0", PKG.target, PKG.glibc, "");
    refused(&env, &["check"], "REPLAY");
    assert_eq!(feed.active(), Path::new("9.0.0"));
}

#[test]
fn u07_concurrent_tick_and_open_session_do_not_switch_or_touch_attachment() {
    let env = Env::new();
    let feed = Feed::new(&env);
    feed.publish("9.1.0", PKG.target, PKG.glibc, "");
    ok(&env, &["auto", "on"]);
    let locks = env.dir.join("state/ntl/locks");
    let scheduler = fs::File::open(locks.join("update.lock")).unwrap();
    scheduler.lock().unwrap();
    assert_eq!(feed.tick()["status"], "CHECK_IN_PROGRESS");
    drop(scheduler);
    let lease = fs::File::open(locks.join("update-activation.lock")).unwrap();
    lease.lock_shared().unwrap();
    let attachment = env.dir.join("state/ntl/staged-image");
    fs::write(&attachment, b"image bytes").unwrap();
    assert_eq!(feed.tick()["status"], "DEFERRED_BUSY");
    assert_eq!(feed.active(), Path::new("9.0.0"));
    assert_eq!(fs::read(&attachment).unwrap(), b"image bytes");
    assert_eq!(feed.tick()["status"], "NOT_DUE");
    drop(lease);
    fs::write(env.dir.join("clock"), "301").unwrap();
    assert_eq!(feed.tick()["status"], "SWITCHED");
    assert_eq!(fs::read(&attachment).unwrap(), b"image bytes");
}

#[test]
fn u08_interrupted_activation_recovers_or_quarantines_by_hash() {
    for (fault, changes_pointer, corrupt_after_switch) in [
        ("before-stage-rename", false, false),
        ("before-update-pointer", false, false),
        ("after-update-pointer", true, false),
        ("after-update-pointer", true, true),
    ] {
        let env = Env::new();
        let feed = Feed::new(&env);
        let release = feed.publish("9.1.0", PKG.target, PKG.glibc, "");
        ok(&env, &["auto", "on"]);
        let crash = feed.command("tick").env("NTL_FAULT", fault).output().unwrap();
        assert_eq!(crash.status.code(), Some(86), "{fault}: {}", String::from_utf8_lossy(&crash.stdout));
        assert_eq!(feed.active(), Path::new(if changes_pointer { "9.1.0" } else { "9.0.0" }));
        if corrupt_after_switch {
            fs::write(versions(&env).join("9.1.0/schema/response.v1.schema.json"), "changed").unwrap();
            let out = common::parse(feed.command("tick").output().unwrap());
            assert_eq!(out.json["error"], "ROLLED_BACK");
            assert_eq!(feed.active(), Path::new("9.0.0"));
            assert_eq!(ok(&env, &["status"])["quarantined_sha256"], release["sha256"]);
            refused(&env, &["check"], "QUARANTINED");
        } else {
            fs::write(env.dir.join("clock"), "86401").unwrap();
            let result = feed.tick();
            if changes_pointer {
                assert_eq!(result["status"], "CURRENT");
            } else {
                assert_eq!(result["status"], "SWITCHED");
            }
            assert_eq!(feed.active(), Path::new("9.1.0"));
        }
        assert!(!entries(&env).iter().any(|e| e.starts_with(".stage-")));
    }

    let env = Env::new();
    let feed = Feed::new(&env);
    feed.publish("9.1.0", PKG.target, PKG.glibc, "");
    ok(&env, &["auto", "on"]);
    let disk = common::parse(feed.command("tick").env("NTL_BROKEN", "update-pointer").output().unwrap());
    assert_eq!(disk.json["error"], "IO");
    assert_eq!(feed.active(), Path::new("9.0.0"));
    assert_eq!(feed.tick()["status"], "NOT_DUE");
    fs::write(env.dir.join("clock"), "86401").unwrap();
    assert_eq!(feed.tick()["status"], "SWITCHED");
}
