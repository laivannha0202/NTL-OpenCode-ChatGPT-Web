//! Strict unified-diff application and symlink-proof file access inside a worktree.
use crate::config::Project;
use crate::policy;
use crate::util::{NtlError, Res, atomic_write, err, fault, io, private_dir, random_hex, sha256, sync_dir};
use rustix::fs::{self as rfs, AtFlags, FileType, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

pub const MAX_FILE: u64 = 512 * 1024;
const MAX_CHANGES: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub path: String,
    /// SHA-256 of the file the diff was written against; null creates a new file.
    pub old_sha256: Option<String>,
    pub diff: String,
}

#[derive(Debug)]
pub struct Planned {
    pub path: String,
    pub old: Option<Vec<u8>>,
    pub new: Vec<u8>,
    pub mode: u32,
    pub warnings: Vec<String>,
}

/// A directory handle; every access below it refuses symlinks and escapes, in one kernel call.
pub struct Root(OwnedFd);

const RESOLVE: ResolveFlags = ResolveFlags::BENEATH.union(ResolveFlags::NO_SYMLINKS).union(ResolveFlags::NO_MAGICLINKS);

fn os(path: &str) -> impl FnOnce(Errno) -> NtlError {
    let path = path.to_string();
    move |e| match e {
        Errno::LOOP | Errno::XDEV => {
            NtlError { code: "PATH", message: format!("{path}: symlink hoặc đường dẫn thoát khỏi worktree") }
        }
        Errno::NOENT => NtlError { code: "NOT_FOUND", message: format!("{path}: không tồn tại") },
        e => NtlError { code: "IO", message: format!("{path}: {e}") },
    }
}

impl Root {
    pub fn open(dir: &Path) -> Res<Self> {
        let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        Ok(Self(rfs::open(dir, flags, Mode::empty()).map_err(os(&dir.to_string_lossy()))?))
    }

    /// Bytes and permission bits of a regular, singly linked file.
    pub fn read(&self, rel: &str) -> Res<(Vec<u8>, u32)> {
        self.read_limited(rel, MAX_FILE)
    }

    pub(crate) fn read_limited(&self, rel: &str, limit: u64) -> Res<(Vec<u8>, u32)> {
        policy::check_path(rel)?;
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        read_fd(rfs::openat2(&self.0, rel, flags, Mode::empty(), RESOLVE).map_err(os(rel))?, rel, limit)
    }

    fn parent(&self, rel: &str, create: bool) -> Res<OwnedFd> {
        let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC;
        let mut dir = self.0.try_clone().map_err(crate::util::io(rel))?;
        for part in rel.rsplit_once('/').into_iter().flat_map(|(parent, _)| parent.split('/')) {
            if create {
                match rfs::mkdirat(&dir, part, Mode::from_raw_mode(0o755)) {
                    Ok(()) => rfs::fsync(&dir).map_err(os(rel))?,
                    Err(Errno::EXIST) => {}
                    Err(e) => return Err(os(rel)(e)),
                }
            }
            dir = rfs::openat2(&dir, part, flags, Mode::empty(), RESOLVE).map_err(os(rel))?;
        }
        Ok(dir)
    }

    /// Replace `rel` only if it still hashes to `expected` (None: must not exist).
    pub fn write(&self, rel: &str, expected: Option<&str>, bytes: &[u8], mode: u32) -> Res<()> {
        policy::check_path(rel)?;
        let dir = self.parent(rel, expected.is_none())?;
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let tmp = format!(".ntl-{}.tmp", random_hex(6)?);
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut file = File::from(rfs::openat(&dir, &tmp, flags, Mode::from_raw_mode(mode)).map_err(os(rel))?);
        let result = (|| {
            file.write_all(bytes).map_err(crate::util::io(rel))?;
            // The process umask must not silently change an existing file's permissions.
            rfs::fchmod(&file, Mode::from_raw_mode(mode)).map_err(os(rel))?;
            file.sync_all().map_err(crate::util::io(rel))?;
            match expected {
                Some(hash) => {
                    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
                    let now = rfs::openat(&dir, name, flags, Mode::empty()).map_err(os(rel))?;
                    if sha256(&read_fd(now, rel, MAX_FILE)?.0) != hash {
                        return err("STALE", format!("{rel}: nội dung đổi giữa lúc kiểm tra và lúc ghi"));
                    }
                    rfs::renameat(&dir, &tmp, &dir, name).map_err(os(rel))
                }
                None => rfs::renameat_with(&dir, &tmp, &dir, name, rfs::RenameFlags::NOREPLACE).map_err(|e| match e {
                    Errno::EXIST => NtlError { code: "STALE", message: format!("{rel}: tệp đã tồn tại") },
                    e => os(rel)(e),
                }),
            }
        })();
        if result.is_err() {
            let _ = rfs::unlinkat(&dir, &tmp, AtFlags::empty());
        }
        result
    }

    /// Remove a file this program created, if it still has the bytes this program wrote.
    pub fn remove(&self, rel: &str, expected: &str) -> Res<()> {
        if sha256(&self.read(rel)?.0) != expected {
            return err("CONFLICT", format!("{rel}: đã bị sửa, không xóa"));
        }
        let dir = self.parent(rel, false)?;
        rfs::unlinkat(&dir, rel.rsplit('/').next().unwrap_or(rel), AtFlags::empty()).map_err(os(rel))
    }

    fn sync_parent(&self, rel: &str) -> Res<()> {
        rfs::fsync(self.parent(rel, false)?).map_err(os(rel))
    }
}

/// Files the user approved for the main tree. The prior working copy is not the Git index.
pub(crate) struct Promotion<'a> {
    pub path: &'a str,
    pub old: Option<(Vec<u8>, u32)>,
    pub new: Vec<u8>,
    pub mode: u32,
}

#[derive(Serialize, Deserialize)]
struct PromotionEntry {
    path: String,
    old: Option<(String, u32)>,
    new: (String, u32),
}

pub(crate) fn promotion_pending(dir: &Path) -> bool {
    dir.join("intent.json").exists()
}

fn close_promotion(dir: &Path) -> Res<()> {
    fs::remove_file(dir.join("intent.json")).map_err(io("take intent"))?;
    sync_dir(dir)?;
    // The marker, not the backup directory, defines whether there is anything to recover.
    let _ = fs::remove_dir_all(dir);
    Ok(())
}

/// Restore only paths still holding exactly this transaction's bytes and mode.
pub(crate) fn rollback_promotion(root: &Root, dir: &Path) -> Res<()> {
    let bytes = fs::read(dir.join("intent.json")).map_err(io("take intent"))?;
    let entries: Vec<PromotionEntry> = serde_json::from_slice(&bytes)
        .map_err(|e| NtlError { code: "RECOVERY", message: format!("không đọc được sổ áp bản vá: {e}") })?;
    let mut conflict = None;
    for (i, entry) in entries.iter().enumerate().rev() {
        let current = match root.read(&entry.path) {
            Ok((bytes, mode)) => Some((sha256(&bytes), mode)),
            Err(e) if e.code == "NOT_FOUND" => None,
            Err(e) => {
                conflict = Some(e.message);
                continue;
            }
        };
        if current == entry.old {
            continue;
        }
        if current.as_ref() != Some(&entry.new) {
            conflict = Some(format!("{} đã đổi; giữ nguyên cả cây chính và bản sao lưu", entry.path));
            continue;
        }
        match &entry.old {
            Some((hash, mode)) => {
                let bytes = fs::read(dir.join(i.to_string())).map_err(io("take backup"))?;
                if sha256(&bytes) != *hash {
                    return err("RECOVERY", format!("{}: bản sao lưu không khớp hash", entry.path));
                }
                root.write(&entry.path, Some(&entry.new.0), &bytes, *mode)?;
            }
            None => root.remove(&entry.path, &entry.new.0)?,
        }
        root.sync_parent(&entry.path)?;
    }
    if let Some(message) = conflict {
        return err("CONFLICT", format!("{message}. Sao lưu: {}", dir.display()));
    }
    close_promotion(dir)
}

pub(crate) fn promote(root: &Root, dir: &Path, plan: &[Promotion<'_>], record: impl FnOnce() -> Res<()>) -> Res<()> {
    private_dir(dir)?;
    let mut entries = Vec::with_capacity(plan.len());
    for (i, file) in plan.iter().enumerate() {
        let old = if let Some((bytes, mode)) = &file.old {
            atomic_write(&dir.join(i.to_string()), bytes, 0o600)?;
            Some((sha256(bytes), *mode))
        } else {
            None
        };
        entries.push(PromotionEntry { path: file.path.to_string(), old, new: (sha256(&file.new), file.mode) });
    }
    atomic_write(&dir.join("intent.json"), &serde_json::to_vec(&entries).expect("serializable"), 0o600)?;
    sync_dir(dir)?;
    sync_dir(dir.parent().expect("promotion backup has a parent"))?;
    let result = (|| {
        for (file, entry) in plan.iter().zip(&entries) {
            let expected = entry.old.as_ref().map(|(hash, _)| hash.as_str());
            root.write(file.path, expected, &file.new, file.mode)?;
            root.sync_parent(file.path)?;
            fault("take-after-write");
        }
        record()
    })();
    if let Err(error) = result {
        rollback_promotion(root, dir)?;
        return Err(error);
    }
    close_promotion(dir)
}

fn read_fd(fd: OwnedFd, rel: &str, limit: u64) -> Res<(Vec<u8>, u32)> {
    let stat = rfs::fstat(fd.as_fd()).map_err(os(rel))?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return err("PATH", format!("{rel}: không phải tệp thường"));
    }
    if stat.st_nlink != 1 {
        return err("PATH", format!("{rel}: có hardlink"));
    }
    let too_large = || err("LIMIT", format!("{rel}: lớn hơn {limit} byte"));
    if stat.st_size as u64 > limit {
        return too_large();
    }
    let mut bytes = Vec::with_capacity(stat.st_size as usize);
    File::from(fd).take(limit + 1).read_to_end(&mut bytes).map_err(crate::util::io(rel))?;
    if bytes.len() as u64 > limit {
        return too_large();
    }
    Ok((bytes, stat.st_mode & 0o777))
}

/// Validate every change and compute every result in memory. Nothing is written.
pub fn plan(root: &Root, project: &Project, changes: &[Change]) -> Res<Vec<Planned>> {
    if changes.is_empty() || changes.len() > MAX_CHANGES {
        return err("SCHEMA", format!("cần 1 đến {MAX_CHANGES} thay đổi"));
    }
    let mut planned: Vec<Planned> = Vec::with_capacity(changes.len());
    for change in changes {
        let rel = change.path.as_str();
        policy::check_path(rel)?;
        if let Some(why) = policy::write_protection(rel, project) {
            return err("PROTECTED", format!("{rel}: {why}"));
        }
        if planned.iter().any(|p| p.path.eq_ignore_ascii_case(rel)) {
            return err("SCHEMA", format!("{rel}: xuất hiện hai lần"));
        }
        let (old, mode) = match (&change.old_sha256, root.read(rel)) {
            (Some(expected), Ok((bytes, mode))) => {
                if &sha256(&bytes) != expected {
                    return err("STALE", format!("{rel}: old_sha256 không khớp tệp hiện tại"));
                }
                (Some(bytes), mode)
            }
            (Some(_), Err(e)) => return Err(e),
            (None, Ok(_)) => return err("STALE", format!("{rel}: tệp đã tồn tại, phải gửi old_sha256")),
            (None, Err(e)) if e.code == "NOT_FOUND" => (None, 0o644),
            (None, Err(e)) => return Err(e),
        };
        let old_text = match std::str::from_utf8(old.as_deref().unwrap_or_default()) {
            Ok(t) if !t.contains('\0') => t,
            _ => return err("PATCH", format!("{rel}: không vá tệp nhị phân")),
        };
        let mut warnings = vec![];
        let new = apply_diff(old_text, &change.diff, rel, old.is_none(), &mut warnings)?;
        if new.len() as u64 > MAX_FILE {
            return err("LIMIT", format!("{rel}: kết quả quá lớn"));
        }
        if old.is_some() && new == old_text {
            return err("PATCH", format!("{rel}: bản vá không thay đổi gì"));
        }
        planned.push(Planned { path: rel.to_string(), new: new.into_bytes(), old, mode, warnings });
    }
    Ok(planned)
}

struct Hunk<'a> {
    start: usize,
    exact: bool,
    lines: Vec<(u8, &'a str)>,
    /// `\ No newline at end of file` seen after a new-side / old-side line.
    new_no_eol: bool,
    old_no_eol: bool,
}

fn apply_diff(old: &str, diff: &str, rel: &str, create: bool, warnings: &mut Vec<String>) -> Res<String> {
    let hunks = parse(diff, rel, create)?;
    let crlf = old.contains("\r\n");
    let mut lines: Vec<&str> = old.split('\n').collect();
    let mut trailing = old.is_empty() || lines.last() == Some(&"");
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let same = |a: &str, b: &str| a.strip_suffix('\r').unwrap_or(a) == b.strip_suffix('\r').unwrap_or(b);
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 16);
    let mut cursor = 0;
    for hunk in &hunks {
        let want: Vec<&str> = hunk.lines.iter().filter(|(k, _)| *k != b'+').map(|(_, t)| *t).collect();
        let fits = |at: usize| at + want.len() <= lines.len() && want.iter().zip(&lines[at..]).all(|(a, b)| same(a, b));
        let stated = if want.is_empty() { hunk.start } else { hunk.start.saturating_sub(1) };
        let at = if want.is_empty() {
            // A pure insertion has no context to check, so its position must come from a well-formed header.
            if !hunk.exact || stated < cursor || stated > lines.len() {
                return err("PATCH", format!("{rel}: hunk chỉ thêm dòng cần header đúng hoặc dòng ngữ cảnh"));
            }
            stated
        } else if stated >= cursor && fits(stated) {
            stated
        } else {
            let mut found = (cursor..lines.len()).filter(|&i| fits(i));
            match (found.next(), found.next()) {
                (Some(i), None) => {
                    warnings.push(format!("{rel}: header ghi dòng {}, ngữ cảnh khớp duy nhất tại dòng {}", hunk.start, i + 1));
                    i
                }
                (None, _) => return err("PATCH", format!("{rel}: ngữ cảnh của hunk @@ -{} không khớp tệp", hunk.start)),
                _ => return err("PATCH", format!("{rel}: ngữ cảnh khớp nhiều vị trí, cần thêm dòng ngữ cảnh")),
            }
        };
        out.extend(lines[cursor..at].iter().map(|s| s.to_string()));
        cursor = at;
        for (kind, text) in &hunk.lines {
            match kind {
                b'+' => {
                    if policy::has_hidden_chars(text) {
                        return err("PATCH", format!("{rel}: dòng thêm chứa ký tự điều khiển hoặc đảo chiều chữ"));
                    }
                    let text = text.strip_suffix('\r').unwrap_or(text);
                    out.push(if crlf { format!("{text}\r") } else { text.to_string() });
                }
                b' ' => {
                    out.push(lines[cursor].to_string());
                    cursor += 1;
                }
                _ => cursor += 1,
            }
        }
        if cursor == lines.len() {
            if hunk.new_no_eol {
                trailing = false;
            } else if hunk.old_no_eol {
                trailing = true;
            }
        }
    }
    out.extend(lines[cursor..].iter().map(|s| s.to_string()));
    let mut text = out.join("\n");
    if trailing && !out.is_empty() {
        text.push('\n');
    }
    Ok(text)
}

fn parse<'a>(diff: &'a str, rel: &str, create: bool) -> Res<Vec<Hunk<'a>>> {
    let bad = |m: &str| err("PATCH", format!("{rel}: {m}"));
    let mut lines = diff.split('\n').peekable();
    while let Some(line) = lines.next_if(|l| !l.starts_with("@@")) {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(p) = line.strip_prefix("--- ").or_else(|| line.strip_prefix("+++ ")) {
            let p = p.split('\t').next().unwrap_or(p);
            let bare = p.strip_prefix("a/").or_else(|| p.strip_prefix("b/")).unwrap_or(p);
            let null_ok = p == "/dev/null" && create && line.starts_with("---");
            if bare != rel && p != rel && !null_ok {
                return bad("header diff không khớp path (không hỗ trợ xóa hoặc đổi tên)");
            }
        } else if !(line.is_empty()
            || line.starts_with("diff --git ")
            || line.starts_with("index ")
            || (create && line == "new file mode 100644"))
        {
            return bad("header không được hỗ trợ (đổi mode, xóa, đổi tên, submodule hoặc binary)");
        }
    }
    let mut hunks = vec![];
    while let Some(header) = lines.next() {
        if header.trim().is_empty() {
            continue;
        }
        let Some((start, old_n, new_n)) = header_numbers(header) else {
            return bad("nội dung thừa ngoài hunk hoặc header @@ sai");
        };
        let mut hunk = Hunk { start, exact: false, lines: vec![], new_no_eol: false, old_no_eol: false };
        let (mut o, mut n) = (0, 0);
        while let Some(line) = lines.peek().copied() {
            let done = o == old_n && n == new_n;
            if line.starts_with("\\ ") {
                match hunk.lines.last() {
                    Some((b'-', _)) => hunk.old_no_eol = true,
                    Some((b'+', _)) => hunk.new_no_eol = true,
                    Some(_) => (hunk.old_no_eol, hunk.new_no_eol) = (true, true),
                    None => return bad("dấu \\ đứng sai chỗ"),
                }
                lines.next();
                continue;
            }
            // Models often miscount. Past the stated length, keep reading only what is unambiguously a hunk line.
            if line.starts_with("@@")
                || (done && (line.trim().is_empty() || line.starts_with("--- ") || line.starts_with("diff ")))
            {
                break;
            }
            let (kind, text) = match line.as_bytes().first() {
                Some(k @ (b' ' | b'+' | b'-')) => (*k, &line[1..]),
                None if lines.clone().all(|l| l.trim().is_empty()) => break,
                None | Some(b'\r') => (b' ', line),
                _ => return bad("dòng trong hunk phải bắt đầu bằng khoảng trắng, + hoặc -"),
            };
            o += usize::from(kind != b'+');
            n += usize::from(kind != b'-');
            hunk.lines.push((kind, text));
            lines.next();
        }
        hunk.exact = o == old_n && n == new_n;
        if !hunk.lines.iter().any(|(k, _)| *k != b' ') {
            return bad("hunk không có dòng thêm hoặc bớt");
        }
        hunks.push(hunk);
    }
    if hunks.is_empty() { bad("không có hunk nào") } else { Ok(hunks) }
}

fn header_numbers(line: &str) -> Option<(usize, usize, usize)> {
    let mut parts = line.strip_prefix("@@ -")?.split(" @@").next()?.split(" +");
    let range = |s: &str| -> Option<(usize, usize)> {
        let (a, b) = s.split_once(',').unwrap_or((s, "1"));
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    };
    let (start, old) = range(parts.next()?)?;
    let (_, new) = range(parts.next()?)?;
    Some((start, old, new))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(old: &str, diff: &str) -> Res<String> {
        apply_diff(old, diff, "f", old.is_empty(), &mut vec![])
    }

    #[test]
    fn applies_and_relocates_only_when_unique() {
        assert_eq!(run("a\nb\nc\n", "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n").unwrap(), "a\nB\nc\n");
        // Wrong line number and wrong counts, but one possible position.
        assert_eq!(run("x\na\nb\nc\n", "@@ -9,1 +9,1 @@\n a\n-b\n+B\n").unwrap(), "x\na\nB\nc\n");
        assert_eq!(run("b\nb\n", "@@ -9 +9 @@\n-b\n+B\n").unwrap_err().code, "PATCH");
        assert_eq!(run("a\n", "@@ -1 +1 @@\n-zzz\n+B\n").unwrap_err().code, "PATCH");
    }

    #[test]
    fn keeps_line_endings_and_final_newline() {
        assert_eq!(run("a\r\nb\r\n", "@@ -1,2 +1,2 @@\n a\n-b\n+B\n").unwrap(), "a\r\nB\r\n");
        assert_eq!(
            run("a\nb", "@@ -2 +2 @@\n-b\n\\ No newline at end of file\n+B\n\\ No newline at end of file\n").unwrap(),
            "a\nB"
        );
        assert_eq!(run("a\nb", "@@ -2 +2 @@\n-b\n\\ No newline at end of file\n+B\n").unwrap(), "a\nB\n");
        assert_eq!(run("a\nb\n", "@@ -2 +2 @@\n-b\n+B\n\\ No newline at end of file\n").unwrap(), "a\nB");
        assert_eq!(run("", "--- /dev/null\n+++ b/f\n@@ -0,0 +1,2 @@\n+a\n+b\n").unwrap(), "a\nb\n");
    }

    #[test]
    fn removed_line_that_looks_like_a_header_stays_a_removal() {
        assert_eq!(run("-- old\nz\n", "@@ -1,2 +1,2 @@\n--- old\n+-- new\n z\n").unwrap(), "-- new\nz\n");
    }

    #[test]
    fn rejects_metadata_changes_and_hidden_text() {
        for diff in [
            "old mode 100644\nnew mode 100755\n@@ -1 +1 @@\n-a\n+b\n",
            "deleted file mode 100644\n@@ -1 +0,0 @@\n-a\n",
            "GIT binary patch\nliteral 1\n",
            "--- a/other\n+++ b/other\n@@ -1 +1 @@\n-a\n+b\n",
            "@@ -1 +1 @@\n-a\n+b\u{202e}c\n",
            "@@ -1 +1 @@\n-a\n+b\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n",
            "",
        ] {
            assert_eq!(run("a\n", diff).unwrap_err().code, "PATCH", "{diff:?}");
        }
    }
}
