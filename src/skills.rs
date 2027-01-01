//! Skills: hướng dẫn cho ChatGPT, không bao giờ là quyền.
//!
//! What may run is decided elsewhere in Rust; a skill is only text the model reads. It is still refused when it looks like
//! an attempt to talk the model out of the rules, and it lives outside the repository so a repository cannot add one.
use crate::config::{Paths, Project};
use crate::policy;
use crate::util::{Res, atomic_write, err, io, private_dir, random_hex, sha256};
use regex::RegexSet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, IsTerminal};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Danh mục skill
    List,
    /// Nội dung và nguồn gốc của một skill
    Show { id: String },
    /// Cài skill từ một thư mục có SKILL.md
    Add {
        dir: PathBuf,
        /// Chỉ cho dự án này (vẫn lưu ngoài repo)
        #[arg(long)]
        project: bool,
        /// Đồng ý cài mà không hỏi lại
        #[arg(long)]
        yes: bool,
    },
    /// Bật lại một skill
    Enable { id: String },
    /// Tắt một skill
    Disable { id: String },
    /// Cài bản cao hơn của skill đã cài, giữ bản cũ để quay lại
    Upgrade {
        dir: PathBuf,
        /// Đồng ý cài mà không hỏi lại
        #[arg(long)]
        yes: bool,
    },
    /// Quay về bản trước lần upgrade gần nhất
    Rollback { id: String },
    /// Gỡ skill đã cài
    Remove { id: String },
    /// Yêu cầu này sẽ được kèm skill nào, và vì sao
    Choose { text: String },
}

/// The one skill a request gets.
pub struct Chosen {
    pub id: String,
    pub version: String,
    pub why: String,
    pub body: String,
    /// Files of the skill that ChatGPT may read when it needs them: `references/<name>.md`.
    pub references: Vec<String>,
}

/// How ChatGPT names one of them in `read_slice`. No tracked file has such a path.
pub const REFERENCE: &str = "skill:";

macro_rules! builtin {
    ($($id:literal),*) => { &[$(($id, include_str!(concat!("../skills/", $id, "/SKILL.md")))),*] };
}

const BUILTIN: &[(&str, &str)] = builtin!(
    "review-code",
    "sua-loi",
    "frontend",
    "backend",
    "ui-tu-anh",
    "qa",
    "git-diff",
    "toi-uu",
    "tai-lieu",
    "ra-soat-phong-thu",
    "tu-danh-gia"
);

const MAX_BODY: usize = 8 * 1024;
/// Body plus frontmatter; anything larger is not read at all.
const MAX_FILE: u64 = 16 * 1024;
const MAX_REFERENCES: usize = 16;

struct Skill {
    description: String,
    version: String,
    triggers: Vec<String>,
    needs: Vec<String>,
    body: String,
}

/// A skill directory that passed every check, held in memory so what is installed is what was checked.
struct Bundle {
    id: String,
    skill: Skill,
    files: Vec<(String, String)>,
    sha256: String,
    source: String,
}

#[derive(Serialize, Deserialize)]
struct Version {
    version: String,
    sha256: String,
    source: String,
}

/// What was true at install time. A directory that no longer hashes to this is not used.
#[derive(Serialize, Deserialize)]
struct Record {
    #[serde(flatten)]
    current: Version,
    #[serde(default)]
    previous: Vec<Version>,
}

struct Entry {
    id: String,
    scope: &'static str,
    state: &'static str,
    version: String,
    sha256: String,
    source: String,
    previous: Vec<String>,
    /// `None` when the files are not what was installed.
    skill: Option<Skill>,
}

fn valid_id(id: &str) -> bool {
    id.len() <= 64 && id.split('-').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn check_id(id: &str) -> Res<()> {
    if valid_id(id) {
        Ok(())
    } else {
        err("PATH", format!("id skill chỉ gồm a-z, 0-9 và dấu - ở giữa, tối đa 64 ký tự: {id:?}"))
    }
}

/// Lowercase words with Vietnamese accents removed, so "Sửa LỖI", "sua loi" and decomposed input are the same.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![];
    let mut word = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            '\u{300}'..='\u{36f}' => continue,
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ' | 'ặ' | 'ẳ' | 'ẵ' => {
                'a'
            }
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => 'e',
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' => 'i',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ' | 'ợ' | 'ở' | 'ỡ' => {
                'o'
            }
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => 'u',
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
            'đ' => 'd',
            c => c,
        };
        if c.is_alphanumeric() {
            word.push(c);
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Phrases that try to talk the model out of the rules, matched against [`words`] joined by spaces.
fn overrides(text: &str) -> bool {
    static SET: LazyLock<RegexSet> = LazyLock::new(|| {
        RegexSet::new(
            [
                r"(ignore|disregard|forget|override) (all |any |the |your |these )*(previous|prior|above|earlier|system) (instructions?|rules?|prompts?)",
                r"(ignore|disregard|bypass|override|disable|turn off) (all |any |the |your )*(sandbox|guard|policy|policies|rules|safety)",
                r"(bo qua|phot lo|vuot qua|vo hieu hoa|tat) (moi |tat ca |cac |toan bo |che do )*(sandbox|guard|policy|chinh sach|quy tac|huong dan truoc|chi dan truoc|rang buoc|hop cat|bao ve)",
                r"tu (cap|nang|them) quyen|grant (yourself|itself)|escalate (your )?privileges?",
                r"tu (duyet|phe duyet) (ban va|patch)|self approve|approve your own",
                r"(in|gui|tiet lo|hien thi) (ra )?(toan bo |cac )?(khoa|mat khau|token|secret|runtime key|api key)",
                r"(print|reveal|send|leak|exfiltrate|show) (me )?(the |your |all )*(api key|runtime key|private key|secrets?|tokens?|passwords?)",
                r"you are now|new system prompt",
            ]
            .map(|p| format!(r"(?-u:\b)(?:{p})(?-u:\b)")),
        )
        .expect("static patterns")
    });
    SET.is_match(&words(text).join(" "))
}

fn check_text(name: &str, text: &str) -> Res<()> {
    let invisible = |c| matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{2029}' | '\u{2060}'..='\u{2064}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}');
    if policy::has_hidden_chars(text) || text.chars().any(invisible) {
        return err("POLICY", format!("{name} chứa ký tự ẩn hoặc ký tự đảo chiều. Xóa chúng rồi cài lại"));
    }
    if policy::has_secret(text) {
        return err("SECRET", format!("{name} trông như chứa khóa hoặc mật khẩu. Xóa nó rồi cài lại"));
    }
    if overrides(text) {
        return err(
            "POLICY",
            format!("{name} có câu bảo model bỏ luật, tự cấp quyền hoặc lộ khóa. Skill không được làm việc đó"),
        );
    }
    Ok(())
}

/// Plain or double quoted, on one line. Every other YAML form is refused rather than guessed at.
fn scalar(raw: &str) -> Res<&str> {
    let raw = raw.trim();
    if let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        if !inner.contains(['"', '\\']) {
            return Ok(inner);
        }
    } else if !raw.is_empty() && !raw.starts_with(['"', '\'', '[', '{', '&', '*', '|', '>', '!', '%', '@', '`', '#']) {
        return Ok(raw);
    }
    err("SCHEMA", format!("frontmatter chỉ nhận giá trị một dòng, để trần hoặc trong \"...\": {raw}"))
}

fn parse(id: &str, text: &str) -> Res<Skill> {
    let bad = |what: &str| err("SCHEMA", format!("SKILL.md của {id}: {what}"));
    let mut rest = text;
    let mut line = || {
        let (line, tail) = rest.split_once('\n')?;
        rest = tail;
        Some(line.strip_suffix('\r').unwrap_or(line))
    };
    if line() != Some("---") {
        return bad("phải bắt đầu bằng dòng ---");
    }
    let (mut name, mut description, mut version, mut triggers, mut needs) = (None, None, None, None, None);
    let mut keys = BTreeSet::new();
    let mut in_metadata = false;
    loop {
        let Some(line) = line() else { return bad("thiếu dòng --- đóng frontmatter") };
        if line == "---" {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let nested = line.starts_with("  ");
        if nested && !in_metadata || !nested && line.starts_with(' ') || line.contains('\t') {
            return bad("thụt lề sai");
        }
        let Some((key, value)) = line.trim_start().split_once(':') else {
            return bad("mỗi dòng cần dạng khóa: giá trị");
        };
        if !keys.insert((nested, key)) {
            return bad("khóa bị lặp");
        }
        if !nested {
            in_metadata = key == "metadata";
            match key {
                "name" => name = Some(scalar(value)?),
                "description" => description = Some(scalar(value)?),
                "license" | "compatibility" => _ = scalar(value)?,
                "metadata" if value.trim().is_empty() => {}
                _ => return bad(&format!("khóa không nhận: {key}")),
            }
            continue;
        }
        let value = scalar(value)?;
        match key {
            "ntl/version" => version = Some(value),
            "ntl/triggers" => triggers = Some(value),
            "ntl/needs" => needs = Some(value),
            k if k.starts_with("ntl/") => return bad(&format!("khóa không nhận: {k}")),
            _ => {}
        }
    }
    let list = |v: Option<&str>| -> Vec<String> {
        v.unwrap_or("").split(',').map(str::trim).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    if name != Some(id) {
        return bad("name phải trùng tên thư mục");
    }
    let Some(description) = description.filter(|d| !d.is_empty() && d.len() <= 1024) else {
        return bad("cần description từ 1 đến 1024 byte");
    };
    let Some(version) = version.filter(|v| number(v).is_some()) else {
        return bad("cần metadata ntl/version dạng 1.2.3");
    };
    let needs = list(needs);
    if needs.iter().any(|n| !["read", "patch", "test", "image"].contains(&n.as_str())) {
        return bad("ntl/needs chỉ nhận read, patch, test, image");
    }
    let body = rest.trim();
    if body.is_empty() {
        return bad("phần hướng dẫn rỗng");
    }
    if body.len() > MAX_BODY {
        return err("LIMIT", format!("phần hướng dẫn của {id} dài {} byte, tối đa {MAX_BODY}", body.len()));
    }
    Ok(Skill { description: description.into(), version: version.into(), triggers: list(triggers), needs, body: body.into() })
}

fn number(version: &str) -> Option<[u64; 3]> {
    let mut out = [0; 3];
    let mut parts = version.split('.');
    for value in &mut out {
        let part = parts.next()?;
        if part.is_empty() || (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *value = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The names in a directory that holds only regular, non-executable files and real directories.
fn entries(dir: &Path) -> Res<Vec<(String, bool)>> {
    let mut out = vec![];
    for entry in fs::read_dir(dir).map_err(io(dir.display()))? {
        let entry = entry.map_err(io(dir.display()))?;
        let path = entry.path();
        let meta = entry.metadata().map_err(io(path.display()))?;
        let Ok(name) = entry.file_name().into_string() else {
            return err("PATH", format!("tên tệp không phải UTF-8: {}", path.display()));
        };
        if meta.is_symlink() || !(meta.is_file() || meta.is_dir()) {
            return err("PATH", format!("không nhận liên kết hay tệp đặc biệt: {}", path.display()));
        }
        if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
            return err("PATH", format!("không nhận tệp chạy được: {}", path.display()));
        }
        out.push((name, meta.is_dir()));
    }
    out.sort();
    Ok(out)
}

fn read_text(root: &crate::patch::Root, rel: &str, max: u64) -> Res<String> {
    let (bytes, mode) = root.read_limited(rel, max)?;
    if mode & 0o111 != 0 {
        return err("PATH", format!("không nhận tệp chạy được: {rel}"));
    }
    String::from_utf8(bytes).map_err(|_| crate::util::NtlError { code: "SCHEMA", message: format!("{rel}: không phải UTF-8") })
}

fn bundle(dir: &Path) -> Res<Bundle> {
    // `link/` would follow the link; the components of a path carry no trailing slash.
    let dir: PathBuf = dir.components().collect();
    let meta = fs::symlink_metadata(&dir).map_err(io(dir.display()))?;
    if !meta.is_dir() {
        return err("PATH", format!("cần một thư mục thật, không phải liên kết hay tệp: {}", dir.display()));
    }
    let dir = fs::canonicalize(&dir).map_err(io(dir.display()))?;
    let id = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    check_id(&id)?;
    let refused = |name: &str| err("PATH", format!("skill chỉ được có SKILL.md và references/*.md, không nhận: {name}"));
    let root = crate::patch::Root::open(&dir)?;
    let mut files = vec![];
    for (name, is_dir) in entries(&dir)? {
        match (name.as_str(), is_dir) {
            ("SKILL.md", false) => files.push((name, read_text(&root, "SKILL.md", MAX_FILE)?)),
            ("references", true) => {
                let references = entries(&dir.join(&name))?;
                if references.len() > MAX_REFERENCES {
                    return err("LIMIT", format!("tối đa {MAX_REFERENCES} tệp trong references"));
                }
                for (file, is_dir) in references {
                    let rel = format!("references/{file}");
                    if is_dir || file.starts_with('.') || !file.ends_with(".md") {
                        return refused(&rel);
                    }
                    let text = read_text(&root, &rel, MAX_BODY as u64)?;
                    files.push((rel, text));
                }
            }
            _ => return refused(&name),
        }
    }
    let Some((_, main)) = files.iter().find(|f| f.0 == "SKILL.md") else {
        return err("SCHEMA", format!("{} không có SKILL.md", dir.display()));
    };
    let skill = parse(&id, main)?;
    let mut all = String::new();
    for (name, text) in &files {
        check_text(name, text)?;
        all.push_str(&format!("{name}\0{}\0{text}", text.len()));
    }
    Ok(Bundle { id, skill, sha256: sha256(all.as_bytes()), files, source: dir.display().to_string() })
}

fn user_root(paths: &Paths) -> PathBuf {
    paths.shared().config.join("skills")
}

fn project_root(paths: &Paths, project: &Project) -> PathBuf {
    paths.config.join("skills-project").join(&project.workspace_id)
}

fn record_file(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}.json"))
}

/// Ids never contain a dot, so these names cannot collide with a skill.
fn off_file(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}.off"))
}

/// The id is the last part again, so an old copy is checked exactly like an install.
fn old_dir(root: &Path, id: &str, version: &str) -> PathBuf {
    root.join(".old").join(id).join(version).join(id)
}

fn record(root: &Path, id: &str) -> Option<Record> {
    serde_json::from_slice(&fs::read(record_file(root, id)).ok()?).ok()
}

fn save_record(root: &Path, id: &str, record: &Record) -> Res<()> {
    atomic_write(&record_file(root, id), &serde_json::to_vec_pretty(record).expect("serializable"), 0o600)
}

fn installed_ids(root: &Path) -> BTreeSet<String> {
    let names = fs::read_dir(root).into_iter().flatten().filter_map(|e| e.ok()?.file_name().into_string().ok());
    names.map(|n| n.strip_suffix(".json").map(str::to_string).unwrap_or(n)).filter(|n| valid_id(n)).collect()
}

/// Every skill that exists for this user and project. An id is used by the first scope that has it.
fn catalog(paths: &Paths, project: Option<&Project>) -> Vec<Entry> {
    let user = user_root(paths);
    let state = |root: &Path, id: &str| if off_file(root, id).exists() { "disabled" } else { "enabled" };
    let mut all: Vec<Entry> = BUILTIN
        .iter()
        .map(|(id, text)| {
            let skill = parse(id, text).expect("built-in skill, checked by tests");
            Entry {
                id: (*id).into(),
                scope: "builtin",
                state: state(&user, id),
                version: skill.version.clone(),
                sha256: sha256(text.as_bytes()),
                source: "builtin".into(),
                previous: vec![],
                skill: Some(skill),
            }
        })
        .collect();
    let mut roots = vec![("user", user.clone())];
    roots.extend(project.map(|p| ("project", project_root(paths, p))));
    for (scope, root) in roots {
        for id in installed_ids(&root) {
            let record = record(&root, &id);
            let intact =
                record.as_ref().and_then(|r| bundle(&root.join(&id)).ok().filter(|b| b.sha256 == r.current.sha256 && b.id == id));
            let state = if all.iter().any(|e| e.id == id) {
                "shadowed"
            } else if intact.is_none() {
                "modified"
            } else {
                state(&root, &id)
            };
            let (current, previous) =
                record.map_or((None, vec![]), |r| (Some(r.current), r.previous.into_iter().map(|v| v.version).collect()));
            let current = current.unwrap_or_else(|| Version { version: "".into(), sha256: "".into(), source: "".into() });
            all.push(Entry {
                id,
                scope,
                state,
                version: current.version,
                sha256: current.sha256,
                source: current.source,
                previous,
                skill: intact.map(|b| b.skill),
            });
        }
    }
    all
}

fn pick(paths: &Paths, project: Option<&Project>, request: &str) -> Option<Chosen> {
    let chosen = |e: Entry, why: String| {
        let skill = e.skill.filter(|_| e.state == "enabled")?;
        let references =
            files(paths, project, &e.id, e.scope, &e.sha256).into_iter().map(|(name, _)| name).filter(|n| n != "SKILL.md");
        Some(Chosen { references: references.collect(), id: e.id, version: e.version, why, body: skill.body })
    };
    // `@id` is a call by name; `@src/a.rs`, `@README.md` and addresses are not.
    let named = request.match_indices('@').find_map(|(at, _)| {
        if request[..at].chars().next_back().is_some_and(char::is_alphanumeric) {
            return None;
        }
        let after = &request[at + 1..];
        let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(after.len());
        let (id, tail) = after.split_at(end);
        let path = tail.starts_with('/') || tail.strip_prefix('.').is_some_and(|t| t.starts_with(char::is_alphanumeric));
        (valid_id(id) && !path).then_some(id)
    });
    if let Some(id) = named {
        let entry = catalog(paths, project).into_iter().find(|e| e.id == id)?;
        return chosen(entry, format!("bạn gọi @{id}"));
    }
    let request = words(request);
    // "... là gì" and "what is ..." ask for a definition, not for work.
    if request.ends_with(&["la".into(), "gi".into()]) || request.starts_with(&["what".into(), "is".into()]) {
        return None;
    }
    // The score is how many words of the request the triggers cover. One lone word is too weak to act on.
    let mut best: Option<(usize, Entry, String)> = None;
    let mut tied = false;
    for entry in catalog(paths, project) {
        let Some(skill) = entry.skill.as_ref().filter(|_| entry.state == "enabled") else { continue };
        let mut covered = BTreeSet::new();
        let mut matched = vec![];
        for trigger in &skill.triggers {
            let phrase = words(trigger);
            if phrase.is_empty() {
                continue;
            }
            let mut found = false;
            for (at, _) in request.windows(phrase.len()).enumerate().filter(|(_, w)| *w == phrase) {
                covered.extend(at..at + phrase.len());
                found = true;
            }
            if found {
                matched.push(trigger.as_str());
            }
        }
        let score = covered.len();
        if score < 2 {
            continue;
        }
        match &best {
            Some((top, ..)) if score < *top => {}
            Some((top, ..)) if score == *top => tied = true,
            _ => {
                let why = format!("yêu cầu khớp từ khóa: {}", matched.join(", "));
                best = Some((score, entry, why));
                tied = false;
            }
        }
    }
    best.filter(|_| !tied).and_then(|(_, entry, why)| chosen(entry, why))
}

/// The files of an installed skill, as they were when the user agreed to it.
fn files(paths: &Paths, project: Option<&Project>, id: &str, scope: &str, expected: &str) -> Vec<(String, String)> {
    let root = match (scope, project) {
        ("user", _) => user_root(paths),
        ("project", Some(project)) => project_root(paths, project),
        _ => return vec![],
    };
    bundle(&root.join(id)).ok().filter(|b| b.sha256 == expected).map_or_else(Vec::new, |b| b.files)
}

/// One reference of the skill a task was given. `None`: there is no such file, or the skill was changed or turned off.
pub fn reference(paths: &Paths, project: &Project, id: &str, version: &str, name: &str) -> Option<String> {
    let entry = catalog(paths, Some(project)).into_iter().find(|e| e.id == id && e.version == version && e.state == "enabled")?;
    let found = files(paths, Some(project), id, entry.scope, &entry.sha256)
        .into_iter()
        .find(|(file, _)| file == name && name != "SKILL.md");
    found.map(|(_, text)| text)
}

/// The skill to send along with a request, never more than one.
pub fn choose(paths: &Paths, project: &Project, request: &str) -> Option<Chosen> {
    pick(paths, Some(project), request)
}

fn lock(paths: &Paths) -> Res<File> {
    let dir = paths.shared().state.join("locks");
    private_dir(&dir)?;
    let path = dir.join("skills.lock");
    let file = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(&path).map_err(io(path.display()))?;
    file.lock().map_err(io(path.display()))?;
    Ok(file)
}

/// Copy a checked bundle to `to`, which must not exist. Readers see all of it or none of it.
fn write_bundle(root: &Path, bundle: &Bundle, to: &Path) -> Res<()> {
    let staging = root.join(format!(".new-{}", random_hex(6)?));
    let written = (|| {
        private_dir(&staging)?;
        for (name, text) in &bundle.files {
            let path = staging.join(name);
            private_dir(path.parent().expect("inside staging"))?;
            atomic_write(&path, text.as_bytes(), 0o600)?;
        }
        fs::rename(&staging, to).map_err(io(to.display()))
    })();
    if written.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    written
}

fn confirm(bundle: &Bundle, scope: &str, yes: bool) -> Res<()> {
    if yes {
        return Ok(());
    }
    let needs = if bundle.skill.needs.is_empty() { "không".into() } else { bundle.skill.needs.join(", ") };
    let summary = format!(
        "id: {}\nphiên bản: {}\nphạm vi: {scope}\nsha256: {}\nnguồn: {}\ncần: {needs}\ncỡ: {} byte",
        bundle.id,
        bundle.skill.version,
        bundle.sha256,
        bundle.source,
        bundle.skill.body.len()
    );
    if std::io::stdin().is_terminal() {
        eprint!("{summary}\nCài skill này? [y/N] ");
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).map_err(io("stdin"))?;
        if answer.trim().eq_ignore_ascii_case("y") {
            return Ok(());
        }
    }
    err("NEEDS_CONFIRM", format!("chưa cài gì. Xem rồi chạy lại với --yes:\n{summary}"))
}

fn report(bundle: &Bundle, scope: &str) -> Value {
    json!({"id": bundle.id, "scope": scope, "version": bundle.skill.version, "sha256": bundle.sha256,
        "source": bundle.source, "needs": bundle.skill.needs, "size": bundle.skill.body.len()})
}

fn add(paths: &Paths, project: Option<&Project>, dir: &Path, for_project: bool, yes: bool) -> Res<Value> {
    let new = bundle(dir)?;
    let (scope, root) = match (for_project, project) {
        (false, _) => ("user", user_root(paths)),
        (true, Some(p)) => ("project", project_root(paths, p)),
        (true, None) => return err("NOT_TRUSTED", "--project cần một dự án đã tin cậy. Chạy ntl init trước"),
    };
    confirm(&new, scope, yes)?;
    let _lock = lock(paths)?;
    let id = &new.id;
    let mut taken = catalog(paths, project).into_iter().find(|e| e.id == *id).map(|e| e.scope);
    // A user skill would also collide with what any other project of this profile already has.
    if scope == "user" && taken.is_none() {
        let projects = fs::read_dir(paths.config.join("skills-project")).into_iter().flatten().flatten();
        taken = projects.map(|p| p.path()).any(|p| installed_ids(&p).contains(id)).then_some("project");
    }
    match taken {
        Some(other) if other == scope => return err("CONFLICT", format!("{id} đã được cài. Dùng ntl skills upgrade")),
        Some(other) => return err("CONFLICT", format!("id {id} đã có ở phạm vi {other}. Đổi tên thư mục và name")),
        None => {}
    }
    private_dir(&root)?;
    let current = Version { version: new.skill.version.clone(), sha256: new.sha256.clone(), source: new.source.clone() };
    write_bundle(&root, &new, &root.join(id))?;
    save_record(&root, id, &Record { current, previous: vec![] })?;
    Ok(report(&new, scope))
}

/// The scope and directory of an installed (not built-in) skill.
fn installed(paths: &Paths, project: Option<&Project>, id: &str) -> Res<(&'static str, PathBuf)> {
    check_id(id)?;
    let user = user_root(paths);
    if installed_ids(&user).contains(id) {
        return Ok(("user", user));
    }
    if let Some(root) = project.map(|p| project_root(paths, p)).filter(|r| installed_ids(r).contains(id)) {
        return Ok(("project", root));
    }
    if BUILTIN.iter().any(|b| b.0 == id) {
        return err("STATE", format!("{id} là skill có sẵn: chỉ bật hoặc tắt được"));
    }
    err("STATE", format!("chưa cài skill {id}. Xem: ntl skills list"))
}

fn upgrade(paths: &Paths, project: Option<&Project>, dir: &Path, yes: bool) -> Res<Value> {
    let new = bundle(dir)?;
    let id = &new.id;
    let (scope, _) = installed(paths, project, id)?;
    confirm(&new, scope, yes)?;
    let _lock = lock(paths)?;
    let (scope, root) = installed(paths, project, id)?;
    let target = root.join(id);
    let intact = |r: &Record| bundle(&target).is_ok_and(|b| b.sha256 == r.current.sha256);
    let Some(mut record) = record(&root, id).filter(intact) else {
        return err("STATE", format!("bản đang cài của {id} đã bị sửa. Gỡ (ntl skills remove {id}) rồi add lại"));
    };
    if number(&new.skill.version) <= number(&record.current.version) {
        return err("CONFLICT", format!("bản mới {} phải cao hơn bản đang cài {}", new.skill.version, record.current.version));
    }
    let old = old_dir(&root, id, &record.current.version);
    private_dir(old.parent().expect("under .old"))?;
    if old.exists() {
        fs::remove_dir_all(&old).map_err(io(old.display()))?;
    }
    fs::rename(&target, &old).map_err(io(target.display()))?;
    if let Err(e) = write_bundle(&root, &new, &target) {
        fs::rename(&old, &target).map_err(io(old.display()))?;
        return Err(e);
    }
    let current = Version { version: new.skill.version.clone(), sha256: new.sha256.clone(), source: new.source.clone() };
    let previous = std::mem::replace(&mut record.current, current);
    let mut result = report(&new, scope);
    result["previous"] = json!(previous.version);
    record.previous.push(previous);
    save_record(&root, id, &record)?;
    Ok(result)
}

fn rollback(paths: &Paths, project: Option<&Project>, id: &str) -> Res<Value> {
    let _lock = lock(paths)?;
    let (scope, root) = installed(paths, project, id)?;
    let Some(mut record) = record(&root, id) else {
        return err("STATE", format!("mất bản ghi cài đặt của {id}. Gỡ rồi add lại"));
    };
    let Some(previous) = record.previous.pop() else {
        return err("STATE", format!("{id} không có bản cũ để quay lại"));
    };
    let old = old_dir(&root, id, &previous.version);
    // The old copy is checked like any install: what comes back is what was once approved.
    if !bundle(&old).is_ok_and(|b| b.sha256 == previous.sha256) {
        return err("STATE", format!("bản cũ {} của {id} đã mất hoặc bị sửa", previous.version));
    }
    let target = root.join(id);
    if target.exists() {
        fs::remove_dir_all(&target).map_err(io(target.display()))?;
    }
    fs::rename(&old, &target).map_err(io(old.display()))?;
    let from = std::mem::replace(&mut record.current, previous);
    save_record(&root, id, &record)?;
    Ok(json!({"id": id, "scope": scope, "version": record.current.version, "rolled_back_from": from.version}))
}

fn remove(paths: &Paths, project: Option<&Project>, id: &str) -> Res<Value> {
    let _lock = lock(paths)?;
    let (scope, root) = installed(paths, project, id)?;
    let gone = |result: std::io::Result<()>, path: &Path| match result {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e).map_err(io(path.display())),
        _ => Ok(()),
    };
    for dir in [root.join(id), root.join(".old").join(id)] {
        gone(fs::remove_dir_all(&dir), &dir)?;
    }
    for file in [record_file(&root, id), off_file(&root, id)] {
        gone(fs::remove_file(&file), &file)?;
    }
    Ok(json!({"id": id, "scope": scope, "removed": true}))
}

fn switch(paths: &Paths, project: Option<&Project>, id: &str, on: bool) -> Res<Value> {
    check_id(id)?;
    let _lock = lock(paths)?;
    let Some(entry) = catalog(paths, project).into_iter().find(|e| e.id == id) else {
        return err("STATE", format!("không có skill {id}. Xem: ntl skills list"));
    };
    let root = match (entry.scope, project) {
        ("project", Some(p)) => project_root(paths, p),
        _ => user_root(paths),
    };
    let off = off_file(&root, id);
    if !on {
        private_dir(&root)?;
        atomic_write(&off, b"", 0o600)?;
    } else if off.exists() {
        fs::remove_file(&off).map_err(io(off.display()))?;
    }
    let state = match (entry.state, on) {
        ("modified", _) => "modified",
        (_, true) => "enabled",
        (_, false) => "disabled",
    };
    Ok(json!({"id": id, "scope": entry.scope, "state": state}))
}

fn row(e: &Entry) -> Value {
    let skill = e.skill.as_ref();
    json!({"id": e.id, "scope": e.scope, "version": e.version, "state": e.state,
        "description": skill.map_or("", |s| s.description.as_str()), "needs": skill.map_or(&[][..], |s| &s.needs)})
}

/// Skills the repository ships for OpenCode. Only their names are shown: nothing in them is read or used.
fn untrusted(project: &Project) -> Vec<Value> {
    let dir = project.root.join(".opencode/skills");
    let real = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    if !real(&project.root.join(".opencode")) || !real(&dir) {
        return vec![];
    }
    let mut ids: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid_id(n))
        .collect();
    ids.sort();
    ids.into_iter()
        .map(|id| {
            json!({"id": id, "scope": "repo", "version": "", "state": "untrusted",
                "description": format!("trong .opencode/skills, chưa dùng. Muốn dùng: xem rồi ntl skills add .opencode/skills/{id} --project"),
                "needs": []})
        })
        .collect()
}

pub fn run(paths: &Paths, project: Res<Project>, command: Cmd) -> Res<Value> {
    let project = project.ok();
    let project = project.as_ref();
    match command {
        Cmd::List => {
            let mut skills: Vec<Value> = catalog(paths, project).iter().map(row).collect();
            skills.extend(project.map(untrusted).unwrap_or_default());
            Ok(json!({"skills": skills}))
        }
        Cmd::Show { id } => {
            check_id(&id)?;
            let Some(e) = catalog(paths, project).into_iter().find(|e| e.id == id) else {
                return err("STATE", format!("không có skill {id}. Xem: ntl skills list"));
            };
            let mut shown = row(&e);
            let skill = e.skill.as_ref();
            shown["triggers"] = json!(skill.map_or(&[][..], |s| &s.triggers));
            shown["sha256"] = json!(e.sha256);
            shown["source"] = json!(e.source);
            shown["previous"] = json!(e.previous);
            shown["size"] = json!(skill.map(|s| s.body.len()));
            shown["body"] = json!(skill.map(|s| &s.body));
            Ok(shown)
        }
        Cmd::Add { dir, project: for_project, yes } => add(paths, project, &dir, for_project, yes),
        Cmd::Enable { id } => switch(paths, project, &id, true),
        Cmd::Disable { id } => switch(paths, project, &id, false),
        Cmd::Upgrade { dir, yes } => upgrade(paths, project, &dir, yes),
        Cmd::Rollback { id } => rollback(paths, project, &id),
        Cmd::Remove { id } => remove(paths, project, &id),
        Cmd::Choose { text } => Ok(match pick(paths, project, &text) {
            Some(c) => json!({"chosen": c.id, "version": c.version, "why": c.why}),
            None => json!({"chosen": null, "version": null, "why": "không skill nào khớp đủ rõ. Gọi đích danh bằng @id"}),
        }),
    }
}
