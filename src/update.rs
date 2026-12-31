//! Updates from a package the user already has. There is no release service, so nothing here uses the network and no
//! signature is trusted unless the user named the key. Versions live side by side and `current` points at one of them,
//! so the version in use keeps working whatever happens to a new one.
use crate::config::{DEFAULT_PROFILE, Paths, Project, valid_profile};
use crate::util::{NtlError, Res, atomic_write, err, io, now, private_dir, random_hex, sha256};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Ghi nhớ khóa công khai ssh ed25519 của người ký gói
    Trust {
        keyfile: PathBuf,
        /// Thay khóa đang tin
        #[arg(long)]
        yes: bool,
    },
    /// Xem một gói .tar.gz: phiên bản, checksum, chữ ký. Không đổi gì
    Check { file: PathBuf },
    /// Kiểm chứng, chạy thử rồi đặt bản mới cạnh bản đang dùng
    Stage {
        file: PathBuf,
        /// Chấp nhận gói không có chữ ký hoặc khi chưa tin khóa nào. Chữ ký sai vẫn bị từ chối
        #[arg(long)]
        unsigned: bool,
    },
    /// Các bản đã có
    List,
    /// Chuyển liên kết current sang một bản đã stage
    Activate {
        version: String,
        #[arg(long)]
        yes: bool,
    },
    /// Quay lại bản trước, giữ nguyên dữ liệu
    Rollback {
        #[arg(long)]
        yes: bool,
    },
    /// Xóa một bản không phải bản đang dùng
    Remove { version: String },
}

const SIGNER: &str = "ntl-release";
const MAX_PACKAGE: u64 = 256 << 20;
const MAX_UNPACKED: u64 = 1 << 30;
const MAX_ENTRIES: usize = 10_000;
const CHECKSUM_NOTE: &str = "checksum nằm cạnh gói chỉ chứng minh tệp không hỏng, không chứng minh ai làm ra nó. \
Chỉ chữ ký hợp lệ với khóa bạn đã tin mới nói được điều đó";

fn versions_dir(paths: &Paths) -> PathBuf {
    paths.home.join(".local/share/ntl-versions")
}

fn signers_file(paths: &Paths) -> PathBuf {
    paths.shared().config.join("release-signers")
}

/// Held by everything that changes the trusted key or the versions.
fn lock(paths: &Paths) -> Res<File> {
    let dir = paths.shared().state.join("locks");
    private_dir(&dir)?;
    let path = dir.join("update.lock");
    let lock = File::options().create(true).truncate(false).write(true).open(&path).map_err(io(path.display()))?;
    lock.lock().map_err(io(path.display()))?;
    Ok(lock)
}

/// Runs a system tool with `input` on stdin, so the bytes that were verified are the bytes that get unpacked.
fn feed(command: &mut Command, input: &[u8]) -> Res<Output> {
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(io(&name))?;
    let mut stdin = child.stdin.take().expect("piped");
    std::thread::scope(|scope| {
        // A tool that stops early closes the pipe; its exit status says what happened.
        scope.spawn(move || stdin.write_all(input));
        child.wait_with_output().map_err(io(&name))
    })
}

fn tar(package: &[u8], args: &[&str]) -> Res<Vec<u8>> {
    let out = feed(Command::new("/usr/bin/tar").env_remove("TAR_OPTIONS").env("LC_ALL", "C").args(args), package)?;
    if !out.status.success() {
        let first = String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("").to_string();
        return err("SCHEMA", format!("gói hỏng, tar không đọc được: {first}. Hãy chép lại tệp gói"));
    }
    Ok(out.stdout)
}

#[derive(Deserialize)]
struct Build {
    name: String,
    version: String,
    commit: String,
    target: String,
    requires_glibc: String,
}

struct Package {
    bytes: Vec<u8>,
    sha256: String,
    /// The single top directory of the archive.
    top: String,
    build: Build,
    changelog: Option<String>,
}

fn numbers(text: &str) -> Vec<u64> {
    text.split('.').map_while(|n| n.parse().ok()).collect()
}

/// `1.2.3` or `1.2.3-rc.1`. It becomes a directory name, so nothing else is accepted.
fn version_key(version: &str) -> Option<(Vec<u64>, &str)> {
    let (core, pre) = version.split_once('-').unwrap_or((version, ""));
    let parts: Vec<u64> = core.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '.';
    (parts.len() == 3 && pre.chars().all(plain) && !version.ends_with('-')).then_some((parts, pre))
}

/// Refuses every archive that could write outside its own directory. Returns the top directory and the member names.
fn inspect(package: &[u8]) -> Res<(String, Vec<String>)> {
    let listing = tar(package, &["--numeric-owner", "--absolute-names", "--quoting-style=escape", "-tvzf", "-"])?;
    let listing = String::from_utf8_lossy(&listing);
    let unsafe_member = |why: &str, name: &str| err("PATH", format!("gói bị từ chối, {why}: {name}"));
    let (mut top, mut names, mut total) = (None::<String>, vec![], 0u64);
    for line in listing.lines() {
        // mode owner size date time name
        let mut rest = line;
        let mut fields = [""; 5];
        for field in &mut fields {
            rest = rest.trim_start();
            (*field, rest) = rest.split_at(rest.find(' ').unwrap_or(rest.len()));
        }
        let name = rest.strip_prefix(' ').unwrap_or(rest);
        let directory = match fields[0].as_bytes().first() {
            Some(b'-') => false,
            Some(b'd') => true,
            _ => return unsafe_member("chỉ nhận tệp thường và thư mục, không nhận liên kết hay thiết bị", name),
        };
        let path = if directory { name.strip_suffix('/').unwrap_or(name) } else { name };
        if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return unsafe_member("đường dẫn tuyệt đối hoặc có ..", name);
        }
        let (first, inside) = path.split_once('/').map_or((path, false), |(first, _)| (first, true));
        if (!directory && !inside) || top.as_ref().is_some_and(|t| t != first) || first.starts_with('-') || first.contains('\\') {
            return unsafe_member("phải có đúng một thư mục gốc", name);
        }
        top.get_or_insert_with(|| first.to_string());
        total = total.saturating_add(fields[2].parse().unwrap_or(u64::MAX));
        names.push(path.to_string());
        if total > MAX_UNPACKED || names.len() > MAX_ENTRIES {
            return err("LIMIT", "gói bung ra quá lớn, bị từ chối");
        }
    }
    let Some(top) = top else { return err("SCHEMA", "gói rỗng") };
    Ok((top, names))
}

fn open_package(file: &Path) -> Res<Package> {
    let meta = fs::metadata(file).map_err(io(file.display()))?;
    if !meta.is_file() || meta.len() > MAX_PACKAGE {
        return err("LIMIT", format!("{} không phải tệp gói hoặc lớn quá 256 MB", file.display()));
    }
    let bytes = fs::read(file).map_err(io(file.display()))?;
    let (top, names) = inspect(&bytes)?;
    let member = |name: &str| -> Res<Option<Vec<u8>>> {
        let path = format!("{top}/{name}");
        if !names.contains(&path) {
            return Ok(None);
        }
        tar(&bytes, &["-xzOf", "-", "--", &path]).map(Some)
    };
    let (Some(json), true) = (member("BUILD.json")?, names.contains(&format!("{top}/ntl"))) else {
        return err("SCHEMA", "đây không phải gói ntl: thiếu BUILD.json hoặc binary ntl");
    };
    let build: Build = match serde_json::from_slice(&json) {
        Ok(b) => b,
        Err(e) => return err("SCHEMA", format!("BUILD.json không hợp lệ: {e}")),
    };
    if build.name != "ntl" || version_key(&build.version).is_none() {
        return err("SCHEMA", "BUILD.json không phải của ntl hoặc phiên bản không hợp lệ");
    }
    let changelog = member("CHANGELOG.md")?.and_then(|text| {
        let text = String::from_utf8_lossy(&text);
        let start = text.find(&format!("## {}", build.version))?;
        let section = &text[start..];
        let end = section[3..].find("\n## ").map_or(section.len(), |at| at + 3);
        Some(crate::util::clip(section[..end].trim_end(), 2000))
    });
    Ok(Package { sha256: sha256(&bytes), bytes, top, build, changelog })
}

/// `MATCH`, `MISMATCH`, `NOT_LISTED` or `MISSING` against the `SHA256SUMS` beside the package.
fn checksum(file: &Path, sha: &str) -> &'static str {
    let Ok(sums) = fs::read_to_string(file.with_file_name("SHA256SUMS")) else { return "MISSING" };
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let listed = sums.lines().find_map(|line| {
        let (sum, listed) = line.split_once(' ')?;
        (listed.trim_start_matches([' ', '*']) == name).then_some(sum)
    });
    match listed {
        None => "NOT_LISTED",
        Some(sum) if sum.eq_ignore_ascii_case(sha) => "MATCH",
        Some(_) => "MISMATCH",
    }
}

fn ssh_keygen(args: &[&std::ffi::OsStr], input: &[u8]) -> Res<Output> {
    feed(Command::new("ssh-keygen").args(args), input)
        .or_else(|e| err("BLOCKED", format!("không chạy được ssh-keygen ({}). Cài gói openssh-client rồi thử lại", e.message)))
}

/// SHA256 fingerprint of a public key line.
fn fingerprint(public_key: &str) -> Res<String> {
    let out = ssh_keygen(&["-l".as_ref(), "-f".as_ref(), "-".as_ref()], public_key.as_bytes())?;
    let text = String::from_utf8_lossy(&out.stdout);
    match text.split_whitespace().nth(1).filter(|_| out.status.success()) {
        Some(print) => Ok(print.to_string()),
        None => err("SCHEMA", "ssh-keygen không đọc được khóa công khai này"),
    }
}

fn trusted_signer(paths: &Paths) -> Option<String> {
    let line = fs::read_to_string(signers_file(paths)).ok()?;
    let key = &line[line.find("ssh-ed25519 ")?..];
    fingerprint(key.trim_end()).ok()
}

/// `VALID`, `INVALID`, `MISSING` or `NO_TRUSTED_KEY`.
fn signature(paths: &Paths, file: &Path, bytes: &[u8]) -> Res<&'static str> {
    let mut sig = file.as_os_str().to_owned();
    sig.push(".sig");
    if !Path::new(&sig).exists() {
        return Ok("MISSING");
    }
    let signers = signers_file(paths);
    if !signers.exists() {
        return Ok("NO_TRUSTED_KEY");
    }
    let args = ["-Y", "verify", "-I", SIGNER, "-n", SIGNER, "-f"].map(std::ffi::OsStr::new);
    let args: Vec<_> = args.into_iter().chain([signers.as_os_str(), "-s".as_ref(), &sig]).collect();
    Ok(if ssh_keygen(&args, bytes)?.status.success() { "VALID" } else { "INVALID" })
}

fn glibc_present() -> Option<String> {
    let out = Command::new("getconf").arg("GNU_LIBC_VERSION").output().ok().filter(|o| o.status.success())?;
    String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1).map(str::to_string)
}

fn arch_ok(build: &Build) -> bool {
    build.target.starts_with(std::env::consts::ARCH) && build.target.contains("linux")
}

fn glibc_ok(build: &Build, present: Option<&str>) -> bool {
    let needed = numbers(build.requires_glibc.trim_start_matches("GLIBC_"));
    !needed.is_empty() && present.is_some_and(|have| numbers(have) >= needed)
}

fn trust(paths: &Paths, keyfile: &Path, yes: bool) -> Res<Value> {
    let text = fs::read_to_string(keyfile).map_err(io(keyfile.display()))?;
    if text.contains("PRIVATE KEY") {
        return err("SECRET", "đây là khóa riêng. Chỉ đưa tệp khóa công khai .pub, và đừng gửi khóa riêng cho ai");
    }
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let (Some(line), None) = (lines.next(), lines.next()) else {
        return err("SCHEMA", "tệp khóa phải có đúng một khóa công khai");
    };
    let mut words = line.split_whitespace();
    let (Some("ssh-ed25519"), Some(blob)) = (words.next(), words.next()) else {
        return err("SCHEMA", "chỉ nhận khóa công khai ssh-ed25519");
    };
    let key = format!("ssh-ed25519 {blob}");
    let print = fingerprint(&key)?;
    let entry = format!("{SIGNER} namespaces=\"{SIGNER}\" {key}\n");
    let _lock = lock(paths)?;
    let old = fs::read_to_string(signers_file(paths)).ok();
    let status = match &old {
        Some(old) if *old == entry => "UNCHANGED",
        Some(_) if !yes => {
            let was = trusted_signer(paths).unwrap_or_else(|| "không đọc được".into());
            return err("NEEDS_CONFIRM", format!("đang tin khóa {was}. Thay bằng {print}: chạy lại với --yes"));
        }
        other => {
            private_dir(&paths.shared().config)?;
            atomic_write(&signers_file(paths), entry.as_bytes(), 0o600)?;
            if other.is_some() { "REPLACED" } else { "TRUSTED" }
        }
    };
    Ok(json!({"status": status, "fingerprint": print}))
}

fn check(paths: &Paths, file: &Path) -> Res<Value> {
    let package = open_package(file)?;
    let present = glibc_present();
    let build = &package.build;
    let signature = signature(paths, file, &package.bytes)?;
    Ok(json!({
        "file": file, "name": build.name, "version": build.version, "commit": build.commit,
        "arch": build.target, "arch_ok": arch_ok(build),
        "glibc_needed": build.requires_glibc, "glibc_present": present, "glibc_ok": glibc_ok(build, present.as_deref()),
        "sha256": package.sha256, "checksum": checksum(file, &package.sha256),
        "signature": signature, "signer": trusted_signer(paths),
        "note": CHECKSUM_NOTE, "changelog": package.changelog,
    }))
}

/// Runs a binary under test with its own empty HOME, so it sees none of the user's data. It is not a sandbox: only
/// packages the user accepted get this far.
fn probe(binary: &Path, home: &Path, args: &[&str]) -> Res<String> {
    let output = home.join("output");
    let mut command = Command::new(binary);
    command.args(args).env_clear().env("HOME", home).current_dir(home);
    for (name, dir) in
        [("XDG_CONFIG_HOME", "config"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache"), ("XDG_DATA_HOME", "data")]
    {
        command.env(name, home.join(dir));
    }
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    let file = File::create(&output).map_err(io(output.display()))?;
    command.stdin(Stdio::null()).stdout(file).stderr(Stdio::null());
    let what = args.join(" ");
    let failed = |why: String| NtlError {
        code: "BLOCKED",
        message: format!("bản mới không qua được chạy thử `ntl {what}`: {why}. Chưa stage gì"),
    };
    let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        match child.try_wait().map_err(io("chạy thử"))? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed("quá 60 giây".into()));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let mut text = vec![];
    File::open(&output).and_then(|f| f.take(1 << 16).read_to_end(&mut text)).map_err(io(output.display()))?;
    let text = String::from_utf8_lossy(&text).trim_end().to_string();
    if !status.success() {
        return Err(failed(format!("{status}. {}", crate::util::clip(&text, 600))));
    }
    Ok(text)
}

/// Settings and project records only: JSON files and the chosen profile. Keys and browser data never match.
fn copy_config(from: &Path, to: &Path) -> Res<()> {
    let Ok(entries) = fs::read_dir(from) else { return Ok(()) };
    for entry in entries {
        let entry = entry.map_err(io(from.display()))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        // Does not follow symlinks, so nothing outside the config directory is ever copied.
        let kind = entry.file_type().map_err(io(source.display()))?;
        if kind.is_dir() {
            copy_config(&source, &target)?;
        } else if kind.is_file() && (source.extension().is_some_and(|e| e == "json") || entry.file_name() == "active-profile") {
            private_dir(to)?;
            let bytes = fs::read(&source).map_err(io(source.display()))?;
            atomic_write(&target, &bytes, 0o600)?;
        }
    }
    Ok(())
}

#[derive(Deserialize, Default)]
struct Staged {
    package_sha256: String,
    binary_sha256: String,
    signature: String,
    staged_at: u64,
}

fn staged(dir: &Path) -> Option<Staged> {
    serde_json::from_slice(&fs::read(dir.join("STAGED.json")).ok()?).ok()
}

fn file_sha256(path: &Path) -> Res<String> {
    fs::read(path).map(|b| sha256(&b)).map_err(io(path.display()))
}

/// What interrupted stages, switches and removals leave behind. Callers hold the lock.
fn sweep(versions: &Path) {
    for entry in fs::read_dir(versions).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".stage-") {
            let _ = fs::remove_dir_all(entry.path());
        } else if name.starts_with(".current-") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn stage(paths: &Paths, file: &Path, unsigned: bool) -> Res<Value> {
    let package = open_package(file)?;
    let build = &package.build;
    let signature = signature(paths, file, &package.bytes)?;
    if signature == "INVALID" {
        return err("UNAUTHORIZED", "chữ ký không khớp với khóa đang tin. Đừng dùng gói này");
    }
    if checksum(file, &package.sha256) == "MISMATCH" {
        return err("CONFLICT", "sha256 của gói khác với SHA256SUMS cạnh nó. Tệp hỏng hoặc bị đổi, hãy lấy lại gói");
    }
    if signature != "VALID" && !unsigned {
        let why =
            if signature == "MISSING" { "gói không có chữ ký .sig" } else { "chưa tin khóa nào (ntl update trust)" };
        return err("NEEDS_CONFIRM", format!("{why}. Nếu bạn biết chắc nguồn gói, chạy lại với --unsigned"));
    }
    if !arch_ok(build) {
        return err("BLOCKED", format!("gói cho {}, máy này là {} linux", build.target, std::env::consts::ARCH));
    }
    let present = glibc_present();
    if !glibc_ok(build, present.as_deref()) {
        let have = present.as_deref().unwrap_or("không rõ");
        return err("BLOCKED", format!("gói cần {}, máy này có glibc {have}", build.requires_glibc));
    }

    let _lock = lock(paths)?;
    let versions = versions_dir(paths);
    private_dir(&versions)?;
    sweep(&versions);
    let target = versions.join(&build.version);
    let report = |status: &str, migration: Option<&str>, record: &Staged| {
        json!({"status": status, "version": build.version, "path": target.join("ntl"), "sha256": record.binary_sha256,
            "package_sha256": record.package_sha256, "signature": record.signature, "staged_at": record.staged_at,
            "migration": migration, "next": format!("ntl update activate {} --yes", build.version)})
    };
    let exists = target.symlink_metadata().is_ok();
    if exists && let Some(record) = staged(&target) {
        if record.package_sha256 == package.sha256 && file_sha256(&target.join("ntl"))? == record.binary_sha256 {
            return Ok(report("UNCHANGED", None, &record));
        }
        return other_bytes(&build.version);
    }

    let work = versions.join(format!(".stage-{}", random_hex(6)?));
    private_dir(&work)?;
    let result = (|| {
        let unpacked = work.join("unpacked");
        private_dir(&unpacked)?;
        let into = unpacked.to_str().map_or_else(|| err("PATH", "đường dẫn HOME không phải UTF-8"), Ok)?;
        tar(&package.bytes, &["--no-same-owner", "--no-same-permissions", "-xzf", "-", "-C", into])?;
        let root = unpacked.join(&package.top);
        let binary = root.join("ntl");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).map_err(io(binary.display()))?;
        let binary_sha256 = file_sha256(&binary)?;
        // A version copied in by hand has no record: it is the same only if its binary is.
        if exists {
            if file_sha256(&target.join("ntl")).ok().as_ref() != Some(&binary_sha256) {
                return other_bytes(&build.version);
            }
            let record = Staged { binary_sha256, ..Staged::default() };
            return Ok(report("UNCHANGED", None, &record));
        }

        let home = work.join("smoke");
        private_dir(&home)?;
        let said = probe(&binary, &home, &["--version"])?;
        if said != format!("ntl {}", build.version) {
            return err("SCHEMA", format!("binary tự nhận là {said:?}, BUILD.json ghi {}. Chưa stage gì", build.version));
        }
        probe(&binary, &home, &["doctor"])?;
        // Versions before 0.6 have neither command to try.
        let migration = if version_key(&build.version).is_some_and(|(v, _)| v >= vec![0, 6, 0]) {
            let copy = work.join("migration");
            private_dir(&copy)?;
            copy_config(&paths.shared().config, &copy.join("config/ntl"))?;
            probe(&binary, &copy, &["--json", "settings"])?;
            probe(&binary, &copy, &["--json", "profile", "list"])?;
            "PASS"
        } else {
            "SKIPPED"
        };

        let record =
            Staged { package_sha256: package.sha256.clone(), binary_sha256, signature: signature.into(), staged_at: now() };
        let bytes = serde_json::to_vec_pretty(&json!({"package_sha256": record.package_sha256,
            "binary_sha256": record.binary_sha256, "signature": record.signature, "staged_at": record.staged_at,
            "commit": build.commit}))
        .expect("serializable");
        atomic_write(&root.join("STAGED.json"), &bytes, 0o600)?;
        File::open(&binary).and_then(|f| f.sync_all()).map_err(io(binary.display()))?;
        if std::env::var_os("NTL_FAULT").is_some_and(|v| v == "before-stage-rename") && cfg!(debug_assertions) {
            std::process::exit(86);
        }
        fs::rename(&root, &target).map_err(io(target.display()))?;
        Ok(report("STAGED", Some(migration), &record))
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

fn other_bytes<T>(version: &str) -> Res<T> {
    err("CONFLICT", format!("đã có bản {version} với nội dung khác. Gỡ trước nếu muốn thay: ntl update remove {version}"))
}

/// The version `current` points at.
fn current(versions: &Path) -> Res<Option<String>> {
    let link = versions.join("current");
    match fs::read_link(&link) {
        Ok(to) => Ok(to.to_str().map(|v| v.trim_end_matches('/').to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => err("CONFLICT", format!("{} không phải symlink. Xóa hoặc đổi tên nó rồi thử lại", link.display())),
    }
}

fn previous(versions: &Path) -> Option<String> {
    let text = fs::read_to_string(versions.join("previous")).ok()?;
    Some(text.trim().to_string()).filter(|v| version_key(v).is_some())
}

/// The directory of a version that exists. The name is checked first, so it can never point elsewhere.
fn installed(versions: &Path, version: &str) -> Res<PathBuf> {
    let dir = versions.join(version);
    if version_key(version).is_none() || !dir.join("ntl").is_file() {
        return err("STATE", format!("không có bản {version:?}. Xem: ntl update list"));
    }
    Ok(dir)
}

fn list(paths: &Paths) -> Res<Value> {
    let versions = versions_dir(paths);
    let current = current(&versions)?;
    let mut names: Vec<String> = fs::read_dir(&versions)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|v| installed(&versions, v).is_ok())
        .collect();
    names.sort_by(|a, b| version_key(a).cmp(&version_key(b)));
    let all = names
        .iter()
        .map(|version| {
            let dir = versions.join(version);
            let record = staged(&dir);
            Ok(json!({"version": version, "sha256": file_sha256(&dir.join("ntl"))?,
                "package_sha256": record.as_ref().map(|r| &r.package_sha256), "signature": record.as_ref().map(|r| &r.signature),
                "staged_at": record.as_ref().map(|r| r.staged_at), "current": current.as_ref() == Some(version)}))
        })
        .collect::<Res<Vec<_>>>()?;
    Ok(json!({"current": current, "previous": previous(&versions), "trusted_signer": trusted_signer(paths), "versions": all}))
}

/// Switching under a request would leave its answer to a different version than the one that asked.
fn refuse_busy(paths: &Paths) -> Res<()> {
    let shared = paths.shared();
    let others = [&shared.config, &shared.state]
        .into_iter()
        .flat_map(|dir| fs::read_dir(dir.join("profiles")).into_iter().flatten().flatten())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|id| valid_profile(id));
    for id in std::iter::once(DEFAULT_PROFILE.to_string()).chain(others) {
        if crate::relay::any_busy(&shared.for_profile(&id)) {
            return err("BUSY", format!("hồ sơ {id} đang có yêu cầu chạy dở. Chờ nó xong hoặc hủy trong OpenCode rồi đổi bản"));
        }
    }
    Ok(())
}

fn backup(paths: &Paths, versions: &Path) -> Res<PathBuf> {
    let root = versions.join("backup");
    private_dir(&root)?;
    let time = now();
    let mut dir = root.join(time.to_string());
    let mut again = 1;
    while dir.exists() {
        dir = root.join(format!("{time}-{again}"));
        again += 1;
    }
    private_dir(&dir)?;
    copy_config(&paths.shared().config, &dir)?;
    Ok(dir)
}

fn shell_word(path: &Path) -> String {
    let text = path.to_string_lossy();
    if text.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        text.into_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// `None` rolls back to the version used before.
fn switch(paths: &Paths, version: Option<&str>, yes: bool) -> Res<Value> {
    let _lock = lock(paths)?;
    let versions = versions_dir(paths);
    let old = current(&versions)?;
    let version = match version {
        Some(v) => v.to_string(),
        None => match previous(&versions).filter(|p| old.as_ref() != Some(p)) {
            Some(v) => v,
            None => return err("STATE", "chưa có bản trước để quay lại"),
        },
    };
    let dir = installed(&versions, &version)?;
    let command = shell_word(&versions.join("current/ntl"));
    let next = format!("chạy: {command}. ~/.local/bin/ntl và plugin không bị đổi; muốn đổi cả chúng: {command} install");
    if old.as_ref() == Some(&version) {
        return Ok(json!({"status": "UNCHANGED", "current": version, "previous": previous(&versions), "command": command,
            "backup": null, "next": next}));
    }
    if let Some(record) = staged(&dir)
        && file_sha256(&dir.join("ntl"))? != record.binary_sha256
    {
        return err("CONFLICT", format!("binary của bản {version} đã đổi sau khi stage. Gỡ rồi stage lại"));
    }
    refuse_busy(paths)?;
    if !yes {
        let from = old.as_deref().unwrap_or("chưa có");
        return err("NEEDS_CONFIRM", format!("sẽ đổi bản đang dùng: {from} → {version}. Chạy lại với --yes"));
    }
    let backup = backup(paths, &versions)?;
    if let Some(old) = &old {
        atomic_write(&versions.join("previous"), old.as_bytes(), 0o600)?;
    }
    let temp = versions.join(format!(".current-{}", random_hex(6)?));
    symlink(&version, &temp).map_err(io(temp.display()))?;
    fs::rename(&temp, versions.join("current")).map_err(io("current"))?;
    Ok(json!({"status": "SWITCHED", "current": version, "previous": old, "command": command, "backup": backup, "next": next}))
}

fn remove(paths: &Paths, version: &str) -> Res<Value> {
    let _lock = lock(paths)?;
    let versions = versions_dir(paths);
    let dir = installed(&versions, version)?;
    let current = current(&versions)?;
    if current.as_deref() == Some(version) {
        return err("STATE", format!("{version} là bản đang dùng. Đổi sang bản khác trước: ntl update activate"));
    }
    // Renamed first: an interrupted removal must not leave half a version that still looks installed.
    let gone = versions.join(format!(".stage-{}", random_hex(6)?));
    fs::rename(&dir, &gone).map_err(io(dir.display()))?;
    fs::remove_dir_all(&gone).map_err(io(gone.display()))?;
    if previous(&versions).as_deref() == Some(version) {
        fs::remove_file(versions.join("previous")).map_err(io("previous"))?;
    }
    Ok(json!({"removed": version, "current": current}))
}

pub fn run(paths: &Paths, _project: Res<Project>, command: Cmd) -> Res<Value> {
    match command {
        Cmd::Trust { keyfile, yes } => trust(paths, &keyfile, yes),
        Cmd::Check { file } => check(paths, &file),
        Cmd::Stage { file, unsigned } => stage(paths, &file, unsigned),
        Cmd::List => list(paths),
        Cmd::Activate { version, yes } => switch(paths, Some(&version), yes),
        Cmd::Rollback { yes } => switch(paths, None, yes),
        Cmd::Remove { version } => remove(paths, &version),
    }
}
