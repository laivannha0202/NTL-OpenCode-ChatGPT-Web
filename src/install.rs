//! Shared per-user installer. The global OpenCode configuration is never edited here.
use crate::config::Paths;
use crate::util::{Res, atomic_write, broken, err, io, private_dir, random_hex, sha256};
use rustix::fs::{AtFlags, FlockOperation, Mode, OFlags, RenameFlags, flock, mkdirat, openat, renameat_with, statat, unlinkat};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File, Metadata};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

const TUI: &str = include_str!("../plugin/ntl-web/tui.tsx");
const SERVER: &str = include_str!("../plugin/ntl-web/server.ts");
const MANAGER: &[u8] = include_bytes!("../scripts/user-install.py");
const LAUNCH: &[u8] = b"#!/bin/sh\nexec \"$HOME/.local/share/ntl-versions/current/ntl\" \"$@\"\n";
const LAUNCH_OC: &[u8] = b"#!/bin/sh\nexec \"$HOME/.local/bin/ntl\" go \"$@\"\n";
const PLACEHOLDER: &str = "__NTL_BIN__";
const SMALL: u64 = 1 << 20;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    #[serde(alias = "entries")]
    files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    modes: BTreeMap<PathBuf, u32>,
    #[serde(default)]
    managed: bool,
}

impl Manifest {
    fn record(&self) -> Value {
        if self.managed {
            // Old CLIs require `files`. They must not recognize the launcher as a
            // replaceable standalone binary or remove it after activation/rollback.
            json!({"managed": true, "entries": self.files, "modes": self.modes})
        } else {
            json!({"files": self.files, "modes": self.modes})
        }
    }
}

// Old Python installers stored both launcher ownership and a separate OpenCode setting here.
#[derive(Default, Serialize, Deserialize)]
struct Legacy {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<PathBuf, String>,
    #[serde(flatten)]
    config: BTreeMap<String, Value>,
}

fn manifest_path(paths: &Paths) -> PathBuf {
    paths.state.join("install.json")
}

fn plugin_dir(paths: &Paths) -> PathBuf {
    paths.opencode.join("plugins/ntl-web")
}

fn conflict<T>(path: &Path) -> Res<T> {
    err("CONFLICT", format!("{} không do NTL cài, đã bị sửa hoặc không an toàn; giữ nguyên", path.display()))
}

fn uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

// Walk without following links, including when creating a missing component. Hold the directory
// descriptor for file operations so a concurrent path substitution cannot redirect a write.
fn directory(path: &Path, create: bool) -> Res<Option<File>> {
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return conflict(path);
    }
    let mut fd = File::open("/").map_err(io("/"))?;
    // A rootless namespace can expose the host root's UID as overflowuid (not 0).
    let root_uid = fd.metadata().map_err(io("/"))?.uid();
    for part in components {
        let Component::Normal(name) = part else { return conflict(path) };
        let open = || openat(&fd, name, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty());
        let next = match open() {
            Err(rustix::io::Errno::NOENT) if create => {
                match mkdirat(&fd, name, Mode::from_bits_truncate(0o700)) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => (),
                    Err(e) => return Err(io(path.display())(e.into())),
                }
                open()
            }
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            other => other,
        };
        fd = match next {
            Ok(next) => File::from(next),
            Err(rustix::io::Errno::LOOP | rustix::io::Errno::NOTDIR) => return conflict(path),
            Err(e) => return Err(io(path.display())(e.into())),
        };
        let meta = fd.metadata().map_err(io(path.display()))?;
        if (meta.uid() != uid() && meta.uid() != root_uid)
            || (meta.mode() & 0o022 != 0 && !(meta.uid() == root_uid && meta.mode() & 0o1000 != 0))
        {
            return conflict(path);
        }
    }
    Ok(Some(fd))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    mode: u32,
    size: u64,
    mtime: (i64, i64),
}

impl Stamp {
    fn of(meta: &Metadata) -> Self {
        Self {
            device: meta.dev(),
            inode: meta.ino(),
            mode: meta.mode() & 0o7777,
            size: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
        }
    }
}

fn open_file(parent: &File, name: &std::ffi::OsStr, path: &Path) -> Res<Option<File>> {
    // Check before open, so even a device/FIFO at the destination is never used as input.
    match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(s) if s.st_mode & 0o170000 == 0o100000 && s.st_nlink == 1 && s.st_uid == uid() && s.st_mode & 0o7022 == 0 => (),
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Ok(_) => return conflict(path),
        Err(e) => return Err(io(path.display())(e.into())),
    }
    let fd = openat(parent, name, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())
        .map(File::from)
        .map_err(|e| io(path.display())(e.into()))?;
    let m = fd.metadata().map_err(io(path.display()))?;
    if !m.is_file() || m.uid() != uid() || m.nlink() != 1 || m.mode() & 0o7022 != 0 {
        return conflict(path);
    }
    Ok(Some(fd))
}

fn read_file(path: &Path) -> Res<Option<File>> {
    let Some(parent) = directory(path.parent().expect("file path"), false)? else { return Ok(None) };
    open_file(&parent, path.file_name().expect("file name"), path)
}

fn small(path: &Path) -> Res<Option<(Stamp, Vec<u8>)>> {
    let Some(mut f) = read_file(path)? else { return Ok(None) };
    let before = f.metadata().map_err(io(path.display()))?;
    if before.len() > SMALL {
        return conflict(path);
    }
    let mut bytes = Vec::new();
    (&mut f).take(SMALL + 1).read_to_end(&mut bytes).map_err(io(path.display()))?;
    let stamp = unchanged(&f, &before, path)?;
    Ok(Some((stamp, bytes)))
}

fn unchanged(file: &File, before: &Metadata, path: &Path) -> Res<Stamp> {
    let after = file.metadata().map_err(io(path.display()))?;
    if before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || before.nlink() != after.nlink()
        || Stamp::of(before) != Stamp::of(&after)
    {
        return conflict(path);
    }
    Ok(Stamp::of(&after))
}

#[derive(Clone)]
struct Content {
    stamp: Stamp,
    hash: String,
    elf: bool,
}

fn stream(path: &Path, limit: u64, mut copy: Option<&mut File>) -> Res<Option<Content>> {
    // The kernel already selected this source when it started us; Cargo and package
    // managers can legitimately give that inode more than one name.
    let mut file = if path == Path::new("/proc/self/exe") {
        File::open(path).map_err(io(path.display()))?
    } else {
        let Some(file) = read_file(path)? else { return Ok(None) };
        file
    };
    let before = file.metadata().map_err(io(path.display()))?;
    if before.len() > limit {
        return conflict(path);
    }
    let mut buf = [0; 64 * 1024];
    let mut reader = (&mut file).take(before.len() + 1);
    let mut magic = [0; 4];
    let n = before.len().min(4) as usize;
    reader.read_exact(&mut magic[..n]).map_err(io(path.display()))?;
    let elf = magic == *b"\x7fELF";
    let mut digest = Sha256::new();
    digest.update(&magic[..n]);
    if let Some(out) = copy.as_deref_mut() {
        out.write_all(&magic[..n]).map_err(io(path.display()))?;
    }
    loop {
        let n = reader.read(&mut buf).map_err(io(path.display()))?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
        if let Some(out) = copy.as_deref_mut() {
            out.write_all(&buf[..n]).map_err(io(path.display()))?;
        }
    }
    let mut hash = String::with_capacity(64);
    for b in digest.finalize() {
        write!(&mut hash, "{b:02x}").expect("writing to String");
    }
    Ok(Some(Content { stamp: unchanged(&file, &before, path)?, hash, elf }))
}

fn executable(file: &Content) -> bool {
    file.elf && file.stamp.mode & 0o500 == 0o500
}

fn parse<T: serde::de::DeserializeOwned + Default>(path: &Path, raw: &Option<(Stamp, Vec<u8>)>) -> Res<T> {
    raw.as_ref().map_or_else(
        || Ok(T::default()),
        |(_, bytes)| {
            serde_json::from_slice(bytes)
                .map_err(|e| crate::util::NtlError { code: "CONFLICT", message: format!("{}: {e}", path.display()) })
        },
    )
}

pub fn plugin_state(paths: &Paths) -> (&'static str, String) {
    let path = plugin_dir(paths).join("tui.tsx");
    let record = manifest_path(&paths.shared());
    let manifest: Option<Manifest> = small(&record).and_then(|raw| parse(&record, &raw)).ok();
    match stream(&path, SMALL, None) {
        Ok(Some(have)) if manifest.as_ref().is_some_and(|m| owned(m, &path, &have)) => {
            ("PASS", format!("đã cài tại {}. OpenCode có nạp được hay không: xem scripts/opencode_test.py", path.display()))
        }
        Ok(None) => ("BLOCKED", "chưa cài. Chạy: ntl install".into()),
        _ => ("FAIL", format!("{} đã bị sửa, không an toàn hoặc không do ntl cài", path.display())),
    }
}

fn tui_source(bin: &Path) -> Res<Vec<u8>> {
    match bin.to_str().filter(|s| !s.contains(['"', '\\', '\n', '\r'])) {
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

struct Layout {
    bin: PathBuf,
    plugin: PathBuf,
    versions: PathBuf,
    desktop: PathBuf,
    legacy: PathBuf,
}

impl Layout {
    fn new(paths: &Paths) -> Self {
        Self {
            bin: paths.home.join(".local/bin"),
            plugin: plugin_dir(paths),
            versions: paths.home.join(".local/share/ntl-versions"),
            desktop: paths.data.with_file_name("applications").join("ntl-opencode.desktop"),
            legacy: paths.state.with_file_name("ntl-launcher").join("ownership.json"),
        }
    }

    fn targets(&self) -> [(PathBuf, u32); 6] {
        [
            (self.bin.join("ntl"), 0o700),
            (self.plugin.join("tui.tsx"), 0o644),
            (self.plugin.join("server.ts"), 0o644),
            (self.bin.join("ntl-oc"), 0o700),
            (self.desktop.clone(), 0o600),
            (self.versions.join("user-install.py"), 0o700),
        ]
    }

    fn lock(&self, dry_run: bool) -> Res<Option<File>> {
        let path = self.legacy.with_file_name("lock");
        let Some(parent) = directory(path.parent().expect("lock dir"), !dry_run)? else { return Ok(None) };
        let info = parent.metadata().map_err(io(path.display()))?;
        if info.uid() != uid() || info.mode() & 0o077 != 0 {
            return conflict(&path);
        }
        let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let name = path.file_name().expect("lock name");
        let open = match open_file(&parent, name, &path)? {
            Some(f) => Some(f),
            None if dry_run => None,
            None => Some(File::from(
                openat(&parent, name, flags | OFlags::CREATE, Mode::from_bits_truncate(0o600))
                    .map_err(|e| io(path.display())(e.into()))?,
            )),
        };
        if let Some(f) = &open {
            let m = f.metadata().map_err(io(path.display()))?;
            if !m.is_file() || m.uid() != uid() || m.nlink() != 1 || m.mode() & 0o7777 != 0o600 {
                return conflict(&path);
            }
            flock(f, if dry_run { FlockOperation::LockShared } else { FlockOperation::LockExclusive })
                .map_err(|e| io(path.display())(e.into()))?;
        }
        Ok(open)
    }

    fn current(&self) -> Res<Option<String>> {
        if directory(&self.versions, false)?.is_none() {
            return Ok(None);
        }
        let current = self.versions.join("current");
        let link = match fs::read_link(&current) {
            Ok(link) => link,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return conflict(&current),
        };
        let meta = current.symlink_metadata().map_err(io(current.display()))?;
        let Some(version) = link.to_str().filter(|v| version_name(v) && meta.uid() == uid()) else { return conflict(&current) };
        let binary = self.versions.join(version).join("ntl");
        if !verified_stage(&self.versions.join(version), version, None)? {
            return conflict(&binary);
        }
        Ok(Some(version.to_owned()))
    }
}

fn version_name(version: &str) -> bool {
    let (core, pre) = version.split_once('-').unwrap_or((version, ""));
    core.split('.').count() == 3
        && core.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && !version.ends_with('-')
        && pre.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
}

fn hex_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn verified_stage(dir: &Path, version: &str, legacy: Option<&Content>) -> Res<bool> {
    let staged = dir.join("STAGED.json");
    let receipt: Value = parse(&staged, &small(&staged)?)?;
    let Some(hash) = receipt["binary_sha256"].as_str().filter(|h| hex_hash(h)) else { return Ok(false) };
    if !receipt["package_sha256"].as_str().is_some_and(hex_hash) || legacy.is_some_and(|old| old.hash != hash) {
        return Ok(false);
    }
    let build = dir.join("BUILD.json");
    let build: Value = parse(&build, &small(&build)?)?;
    Ok(build["version"].as_str() == Some(version)
        && stream(&dir.join("ntl"), legacy.map_or(u64::MAX, |old| old.stamp.size), None)?
            .is_some_and(|source| executable(&source) && source.hash == hash))
}

fn verified_legacy(versions: &Path, binary: &Path, content: &Content) -> Res<String> {
    if !executable(content) {
        return conflict(binary);
    }
    let mut matched = None;
    for entry in fs::read_dir(versions).map_err(io(versions.display()))? {
        let entry = entry.map_err(io(versions.display()))?;
        let name = entry.file_name();
        let Some(version) = name.to_str().filter(|v| version_name(v)) else { continue };
        match verified_stage(&entry.path(), version, Some(content)) {
            Ok(true) if matched.is_none() => matched = Some(version.to_owned()),
            Ok(true) => return conflict(binary),
            Ok(false) => (),
            Err(e) if e.code == "CONFLICT" => (),
            Err(e) => return Err(e),
        }
    }
    matched.ok_or_else(|| crate::util::NtlError {
        code: "CONFLICT",
        message: format!("{}: cần bản cũ đã được update stage xác minh; giữ nguyên binary", binary.display()),
    })
}

fn owned(manifest: &Manifest, path: &Path, have: &Content) -> bool {
    manifest.files.get(path) == Some(&have.hash) && manifest.modes.get(path).is_none_or(|mode| *mode == have.stamp.mode)
}

fn owns(manifest: &Manifest, legacy: &Legacy, path: &Path, have: &Content, rust_target: bool, python_mode: Option<u32>) -> bool {
    (rust_target || manifest.modes.contains_key(path)) && owned(manifest, path, have)
        || !manifest.files.contains_key(path)
            && python_mode == Some(have.stamp.mode)
            && legacy.files.get(path) == Some(&have.hash)
}

// Payloads are staged in the destination's directory before the first rename. An exchange keeps
// the old inode for rollback, without copying it, and no-replace never clobbers a newly made file.
enum Payload<'a> {
    Bytes(&'a [u8]),
    Copy(PathBuf, Content),
}

impl Payload<'_> {
    fn hash(&self) -> String {
        match self {
            Self::Bytes(bytes) => sha256(bytes),
            Self::Copy(_, content) => content.hash.clone(),
        }
    }
}

struct Change {
    dir: File,
    path: PathBuf,
    tmp: OsString,
    before: Option<Stamp>,
    after: Option<Stamp>,
    applied: bool,
    temp_owned: bool,
    preserve: bool,
}

impl Change {
    fn stage(path: &Path, before: Option<Stamp>, after: Option<(Payload<'_>, u32)>) -> Res<Self> {
        let dir = directory(path.parent().expect("destination parent"), true)?.expect("created dir");
        if dir.metadata().map_err(io(path.display()))?.uid() != uid() {
            return conflict(path);
        }
        let tmp = OsString::from(format!(".ntl-install-{}", random_hex(12)?));
        let mut change =
            Self { dir, path: path.into(), tmp, before, after: None, applied: false, temp_owned: false, preserve: false };
        if let Some((after, mode)) = after {
            let mut file = File::from(
                openat(
                    &change.dir,
                    &change.tmp,
                    OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
                    Mode::from_bits_truncate(0o600),
                )
                .map_err(|e| io(path.display())(e.into()))?,
            );
            change.temp_owned = true;
            match after {
                Payload::Bytes(bytes) => file.write_all(bytes).map_err(io(path.display()))?,
                Payload::Copy(source, want) => {
                    if !stream(&source, want.stamp.size, Some(&mut file))?
                        .is_some_and(|have| have.stamp == want.stamp && have.hash == want.hash)
                    {
                        return conflict(&source);
                    }
                }
            }
            file.set_permissions(fs::Permissions::from_mode(mode)).and_then(|()| file.sync_all()).map_err(io(path.display()))?;
            change.after = Some(Stamp::of(&file.metadata().map_err(io(path.display()))?));
        }
        Ok(change)
    }

    fn stamp(&self, name: &std::ffi::OsStr) -> Res<Option<Stamp>> {
        open_file(&self.dir, name, &self.path)?
            .map(|f| f.metadata().map(|m| Stamp::of(&m)).map_err(io(self.path.display())))
            .transpose()
    }

    fn switch(&mut self, forward: bool) -> Res<()> {
        let name = self.path.file_name().expect("destination name");
        let (from, to) = if forward { (&self.before, &self.after) } else { (&self.after, &self.before) };
        let parent = directory(self.path.parent().expect("destination parent"), false)?;
        let m = self.dir.metadata().map_err(io(self.path.display()))?;
        if !parent.is_some_and(|d| d.metadata().is_ok_and(|p| p.dev() == m.dev() && p.ino() == m.ino()))
            || &self.stamp(name)? != from
            || &self.stamp(&self.tmp)? != to
        {
            return conflict(&self.path);
        }
        let (source, target, flags) = match (from.is_some(), to.is_some()) {
            (true, true) => (&*self.tmp, name, RenameFlags::EXCHANGE),
            (true, false) => (name, &*self.tmp, RenameFlags::NOREPLACE),
            (false, true) => (&*self.tmp, name, RenameFlags::NOREPLACE),
            (false, false) => unreachable!("empty change"),
        };
        renameat_with(&self.dir, source, &self.dir, target, flags).map_err(|e| io(self.path.display())(e.into()))?;
        self.applied = forward;
        self.temp_owned = from.is_some();
        if &self.stamp(&self.tmp)? != from || &self.stamp(name)? != to {
            // Do not discard either inode if someone raced the rename.
            self.preserve = true;
            return conflict(&self.path);
        }
        self.dir.sync_all().map_err(io(self.path.display()))
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        if self.temp_owned && !self.preserve {
            let _ = unlinkat(&self.dir, &self.tmp, AtFlags::empty());
        }
    }
}

fn commit(mut changes: Vec<Change>) -> Res<()> {
    let result: Res<()> = (|| {
        for (i, change) in changes.iter_mut().enumerate() {
            change.switch(true)?;
            if i == 0 {
                broken("install-after-first-write")?;
            }
            if change.path.ends_with("install.json") {
                broken("install-after-manifest")?;
            }
        }
        Ok(())
    })();
    if let Err(original) = result {
        let mut failed = vec![];
        for change in changes.iter_mut().rev().filter(|c| c.applied) {
            if change.switch(false).is_err() {
                change.preserve = true;
                failed.push(change.path.with_file_name(&change.tmp));
            }
        }
        if !failed.is_empty() {
            return err("RECOVERY", format!("{}; không hoàn tác hết, kiểm tra {:?}", original.message, failed));
        }
        return Err(original);
    }
    Ok(())
}

fn stage_record<T: Serialize>(changes: &mut Vec<Change>, path: &Path, raw: Option<(Stamp, Vec<u8>)>, record: &T) -> Res<()> {
    let bytes = serde_json::to_vec_pretty(record).expect("serializable record");
    if !raw.as_ref().is_some_and(|(_, old)| *old == bytes) {
        changes.push(Change::stage(path, raw.map(|(stamp, _)| stamp), Some((Payload::Bytes(&bytes), 0o600)))?);
    }
    Ok(())
}

fn path_warning(bin: &Path) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    let found = std::env::split_paths(&path)
        .map(|dir| dir.join("ntl"))
        .find(|p| p == bin || fs::metadata(p).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0));
    match found {
        Some(found) if found == bin => None,
        Some(found) => Some(format!("PATH ưu tiên {}. Dùng đường dẫn đầy đủ: {}", found.display(), bin.display())),
        None => Some(format!(
            "PATH thiếu {}. Dùng đường dẫn đầy đủ: {}",
            bin.parent().expect("bin directory").display(),
            bin.display()
        )),
    }
}

pub fn install(paths: &Paths, dry_run: bool, require_managed: bool) -> Res<Value> {
    let paths = paths.shared();
    let layout = Layout::new(&paths);
    let _lock = layout.lock(dry_run)?;
    let current = layout.current()?;
    if require_managed && current.is_none() {
        return err("STATE", "chưa kích hoạt bản trong ntl-versions");
    }
    let managed = current.is_some();
    let record = manifest_path(&paths);
    let raw = small(&record)?;
    let mut manifest: Manifest = parse(&record, &raw)?;
    let legacy_raw = small(&layout.legacy)?;
    let mut legacy: Legacy = parse(&layout.legacy, &legacy_raw)?;
    let bin = layout.bin.join("ntl");
    let tui = tui_source(&bin)?;
    let desktop = if managed {
        let Some(dir) = layout.bin.to_str().filter(|s| !s.contains(['\n', '\r', '"', '`', '$', '%', '\\'])) else {
            return conflict(&layout.bin);
        };
        format!(
            "[Desktop Entry]\nType=Application\nName=OpenCode NTL\nTerminal=true\nExec=\"{dir}/ntl-oc\" --desktop\nIcon=utilities-terminal\nCategories=Development;\n"
        )
    } else {
        String::new()
    };
    let exe = Path::new("/proc/self/exe");
    let mut standalone = if managed {
        None
    } else {
        match stream(exe, u64::MAX, None)? {
            Some(source) if executable(&source) => Some(source),
            _ => return conflict(exe),
        }
    };
    let mut actions = vec![];
    let mut planned = vec![];
    let mut legacy_changed = false;
    let mut backup = None;
    let targets = layout.targets();
    for (i, (path, mut mode)) in targets.into_iter().enumerate().take(if managed { 6 } else { 3 }) {
        let payload = match i {
            0 if !managed => {
                mode = 0o755;
                Payload::Copy(exe.into(), standalone.take().expect("standalone source"))
            }
            0 => Payload::Bytes(LAUNCH),
            1 => Payload::Bytes(&tui),
            2 => Payload::Bytes(SERVER.as_bytes()),
            3 => Payload::Bytes(LAUNCH_OC),
            4 => Payload::Bytes(desktop.as_bytes()),
            5 => Payload::Bytes(MANAGER),
            _ => unreachable!(),
        };
        let want = payload.hash();
        let have = stream(&path, if i == 0 { u64::MAX } else { SMALL }, None)?;
        let action = match have.as_ref() {
            None => "create",
            Some(have) if owns(&manifest, &legacy, &path, have, i <= 2, (i == 0 && managed || i >= 3).then_some(mode)) => {
                if i == 0 && managed && have.elf {
                    if !owned(&manifest, &path, have) {
                        return conflict(&path);
                    }
                    let version = verified_legacy(&layout.versions, &path, have)?;
                    let saved = layout.versions.join("standalone-backups").join(version).join(&have.hash).join("ntl");
                    match stream(&saved, have.stamp.size, None)? {
                        Some(old) if old.hash == have.hash && old.stamp.mode == have.stamp.mode => (),
                        Some(_) => return conflict(&saved),
                        None => planned.push((saved.clone(), None, Payload::Copy(path.clone(), have.clone()), have.stamp.mode)),
                    }
                    backup = Some(saved);
                } else if i == 0 && !managed && !executable(have) {
                    // Never replace a managed launcher, even if `current` was removed.
                    return conflict(&path);
                }
                if have.hash == want && have.stamp.mode == mode { "unchanged" } else { "update" }
            }
            Some(_) => return conflict(&path),
        };
        actions.push(json!({"path": path, "action": action}));
        if action != "unchanged" {
            planned.push((path.clone(), have.map(|h| h.stamp), payload, mode));
        }
        legacy_changed |= legacy.files.remove(&path).is_some();
        manifest.modes.insert(path.clone(), mode);
        manifest.files.insert(path, want);
    }
    if !dry_run {
        let mut changes = planned
            .into_iter()
            .map(|(path, before, payload, mode)| Change::stage(&path, before, Some((payload, mode))))
            .collect::<Res<Vec<_>>>()?;
        manifest.managed |= managed;
        stage_record(&mut changes, &record, raw, &manifest.record())?;
        if legacy_changed {
            stage_record(&mut changes, &layout.legacy, legacy_raw, &legacy)?;
        }
        commit(changes)?;
    }
    Ok(json!({"dry_run": dry_run, "files": actions, "managed": managed, "backup": backup, "path_warning": path_warning(&bin),
        "next": "dùng ntl go để chạy OpenCode cách ly; OpenCode thông thường không được NTL bảo vệ"}))
}

/// Removes only owned, unmodified files. Purge also removes NTL state, config and task worktrees.
pub fn uninstall(paths: &Paths, dry_run: bool, purge: bool) -> Res<Value> {
    let paths = &paths.shared();
    let layout = Layout::new(paths);
    let _lock = layout.lock(dry_run)?;
    let record = manifest_path(paths);
    let raw = small(&record)?;
    let mut manifest: Manifest = parse(&record, &raw)?;
    let legacy_raw = small(&layout.legacy)?;
    let mut legacy: Legacy = parse(&layout.legacy, &legacy_raw)?;
    let mut actions = vec![];
    let mut changes = vec![];
    let mut modified = false;
    let mut legacy_changed = false;
    let mut removed_plugin = false;
    for (i, (path, mode)) in layout.targets().into_iter().enumerate() {
        if !manifest.files.contains_key(&path) && !legacy.files.contains_key(&path) {
            continue;
        }
        let action = match stream(&path, if i == 0 { u64::MAX } else { SMALL }, None) {
            Ok(None) => "missing",
            Ok(Some(have)) if owns(&manifest, &legacy, &path, &have, i <= 2, (i == 0 || i >= 3).then_some(mode)) => {
                if !dry_run {
                    changes.push(Change::stage(&path, Some(have.stamp), None)?);
                    removed_plugin |= path.parent() == Some(layout.plugin.as_path());
                }
                "remove"
            }
            Err(e) if e.code != "CONFLICT" => return Err(e),
            _ => "keep_modified",
        };
        if action == "keep_modified" {
            modified = true;
        } else {
            manifest.files.remove(&path);
            manifest.modes.remove(&path);
            legacy_changed |= legacy.files.remove(&path).is_some();
        }
        actions.push(json!({"path": path, "action": action}));
    }
    let mut purge_dirs = vec![];
    if purge {
        for dir in [&paths.state, &paths.config, &paths.cache] {
            purge_dirs.push((dir, directory(dir, false)?.is_some()));
        }
    }
    let profiles = crate::profile::every(paths);
    let listed: Vec<_> = profiles.iter().map(|(own, label)| {
        json!({"id": own.profile, "label": label, "tunnel_running": crate::tunnel::status(own)["running"] == true})
    }).collect();
    if !dry_run {
        if raw.is_some() {
            stage_record(&mut changes, &record, raw, &manifest.record())?;
        }
        if legacy_changed {
            stage_record(&mut changes, &layout.legacy, legacy_raw, &legacy)?;
        }
        // Stop NTL's own tunnels before removing the executable; never stop an unrelated OpenCode.
        for (own, _) in &profiles {
            if purge {
                if directory(&own.state.join("tunnel"), false)?.is_some()
                    || ["tunnel.json", "tunnel.key"].iter().any(|name| own.config.join(name).symlink_metadata().is_ok())
                {
                    crate::tunnel::forget(own)?;
                }
            } else if crate::tunnel::has_lease(own) {
                let _dir = directory(&own.state.join("tunnel"), false)?;
                let _idle = crate::browser::binding_lock(own)?;
                crate::tunnel::cleanup_leased(own)?;
            }
        }
        commit(changes)?;
        // Only remove the now-empty plugin directory, never other plugin data.
        if removed_plugin && let Ok(Some(parent)) = directory(layout.plugin.parent().expect("plugins"), false) {
            let _ = unlinkat(&parent, "ntl-web", AtFlags::REMOVEDIR);
        }
    }
    if purge {
        let worktrees = profiles.iter().flat_map(|(own, _)| fs::read_dir(own.state.join("worktrees")).into_iter().flatten());
        for entry in worktrees.flatten() {
            actions.push(json!({"path": entry.path(), "action": "remove_worktree"}));
            if !dry_run {
                let _ = crate::util::git(&entry.path(), &["worktree", "remove", "--force", &entry.path().to_string_lossy()]);
            }
        }
        for (dir, existed) in purge_dirs {
            if existed {
                actions.push(json!({"path": dir, "action": "remove_dir"}));
            }
            if !dry_run && directory(dir, false)?.is_some() {
                fs::remove_dir_all(dir).map_err(io(dir.display()))?;
            }
        }
    }
    // A ChatGPT sign-in is never removed as a side effect; `ntl browser forget` does that.
    let mut kept = if purge { vec![] } else { vec![paths.state.clone(), paths.config.clone()] };
    kept.extend(profiles.iter().map(|(own, _)| crate::browser::profile(own)).filter(|p| p.exists()));
    Ok(json!({"dry_run": dry_run, "purge": purge, "profiles": listed, "files": actions, "kept": kept,
        "status": if modified { "KEEP_MODIFIED" } else { "REMOVED" }}))
}
