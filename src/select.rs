//! Decides which tracked files a request is about, with fixed rules and no model. Every choice carries its reason, and
//! what was left out is reported too. Nothing here runs or builds code from the repository.
//!
//! There is no index and no cache: `git grep` answers in tens of milliseconds on ten thousand files, which is a small
//! part of preparing a task, and a cache would need its own rules for every change of branch, content or permission.
use crate::context::{shareable, tracked};
use crate::patch::Root;
use crate::policy;
use crate::util::{Res, err, git};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::LazyLock;

const MAX_FILES: usize = 40;
/// Chosen by ntl rather than named with `--file`: fewer files, and a budget well below the packet limit.
const MAX_AUTO: usize = 16;
const AUTO_BYTES: usize = 96 * 1024;
const WHOLE_FILE: usize = 32 * 1024;
const AROUND: usize = 40;
const HEAD_LINES: usize = 60;
const MAX_SYMBOLS: usize = 8;

const NAMED: u32 = 90;
/// Below this a file only supports the ones the request is really about.
const PRIMARY: u32 = 80;

pub type Ranges = Vec<(usize, usize)>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pick {
    pub path: String,
    pub reasons: Vec<String>,
    /// Lines that will be sent, 1-based and inclusive. Empty means the whole file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Ranges,
    pub bytes: usize,
}

#[derive(Default)]
pub struct Selection {
    pub picks: Vec<Pick>,
    /// Path and why it stays here.
    pub skipped: Vec<(String, String)>,
}

#[derive(Default)]
struct Found {
    score: u32,
    reasons: BTreeSet<String>,
    focus: BTreeSet<usize>,
}

struct Ranking {
    all: Vec<String>,
    found: BTreeMap<String, Found>,
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn stem(path: &str) -> &str {
    name(path).split('.').next().unwrap_or("")
}

fn extension(path: &str) -> &str {
    name(path).rsplit_once('.').map_or("", |(_, e)| e)
}

/// `path`, or `path:first-last` for part of one file.
pub fn parse_spec(spec: &str) -> Res<(&str, Option<(usize, usize)>)> {
    static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+):(\d+)-(\d+)$").expect("static pattern"));
    let Some(m) = RANGE.captures(spec) else { return Ok((spec, None)) };
    let path = m.get(1).expect("group").as_str();
    match (m[2].parse(), m[3].parse()) {
        (Ok(a), Ok(b)) if a >= 1 && a <= b => Ok((path, Some((a, b)))),
        _ => err("SCHEMA", format!("{spec}: khoảng dòng cần dạng đầu-cuối, tính từ 1")),
    }
}

/// Files the user named. They are sent as asked, or refused aloud; never dropped or shortened.
pub fn explicit(root: &Path, specs: &[String]) -> Res<Vec<Pick>> {
    let mut picks: BTreeMap<String, Pick> = BTreeMap::new();
    for spec in specs {
        let (path, range) = parse_spec(spec)?;
        if path.starts_with(':') {
            return err("PATH", "không nhận pathspec đặc biệt của Git");
        }
        if policy::is_sensitive(path) {
            return err("SECRET", format!("{path}: tệp nhạy cảm, không chia sẻ"));
        }
        let files = tracked(root, &[path.to_string()])?;
        if files.is_empty() {
            return err("NOT_FOUND", format!("{path}: không khớp tệp tracked nào được phép chia sẻ"));
        }
        if range.is_some() && files.len() != 1 {
            return err("SCHEMA", format!("{spec}: khoảng dòng chỉ dùng cho một tệp"));
        }
        for path in files {
            let pick = picks.entry(path.clone()).or_insert_with(|| Pick {
                path,
                reasons: vec!["--file".into()],
                lines: range.into_iter().collect(),
                bytes: 0,
            });
            match range {
                Some(range) if !pick.lines.is_empty() => pick.lines = merge([pick.lines.clone(), vec![range]].concat()),
                Some(_) => {}
                None => pick.lines.clear(),
            }
        }
    }
    if picks.len() > MAX_FILES { err("LIMIT", format!("quá {MAX_FILES} tệp")) } else { Ok(picks.into_values().collect()) }
}

pub fn merge(mut ranges: Ranges) -> Ranges {
    ranges.sort_unstable();
    let mut out: Ranges = vec![];
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

impl Ranking {
    fn add(&mut self, path: &str, score: u32, reason: impl Into<String>, line: Option<usize>) {
        let found = self.found.entry(path.to_string()).or_default();
        found.score = found.score.max(score);
        found.reasons.insert(reason.into());
        found.focus.extend(line);
    }

    /// Words of the request that are paths, with the line a compiler or a stack trace put behind them.
    fn mentioned(&mut self, root: &Path, request: &str) -> bool {
        static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^:(\d+)|^", line (\d+)"#).expect("static pattern"));
        let mut trace = false;
        let mut at = 0;
        for word in request.split(|c: char| c.is_whitespace() || "`'\"(),;:".contains(c)) {
            let rest = &request[at + word.len()..];
            at += word.len() + rest.chars().next().map_or(0, char::len_utf8);
            let word = word.trim_end_matches('.').trim_start_matches("./");
            let word = Path::new(word).strip_prefix(root).ok().and_then(Path::to_str).unwrap_or(word);
            if !word.contains('.') {
                continue;
            }
            let line = LINE.captures(rest).and_then(|m| m.get(1).or(m.get(2))?.as_str().parse().ok());
            // A trace may give an absolute path, or one relative to a package inside the repository.
            let same = |f: &str| {
                f == word
                    || (!word.contains('/') && name(f) == word)
                    || (word.contains('/')
                        && (f.ends_with(&format!("/{word}")) || (f.contains('/') && word.ends_with(&format!("/{f}")))))
            };
            let hits: Vec<String> = self.all.iter().filter(|f| same(f)).take(MAX_SYMBOLS).cloned().collect();
            for path in hits {
                match line {
                    Some(n) => self.add(&path, 100, format!("lỗi nêu dòng {n}"), Some(n)),
                    None => self.add(&path, NAMED, "được nêu tên", None),
                }
                trace |= line.is_some();
            }
        }
        trace
    }

    fn grep(&self, root: &Path, args: &[&str]) -> Vec<String> {
        // Exit code 1 means no match.
        let out = git(root, &[&["grep", "-I", "-z"], args].concat()).unwrap_or_default();
        String::from_utf8_lossy(&out).lines().map(str::to_string).collect()
    }

    /// Identifiers in the request: who defines them, then who uses them.
    fn symbols(&mut self, root: &Path, request: &str) {
        static WORD: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(`?)([A-Za-z_][A-Za-z0-9_]{2,})(`|\(|::)?").expect("static pattern"));
        let known: HashSet<String> = self.all.iter().map(|f| stem(f).to_string()).collect();
        let mut seen = BTreeSet::new();
        for m in WORD.captures_iter(request) {
            let word = &m[2];
            let camel = word.bytes().skip(1).any(|b| b.is_ascii_uppercase()) && word.bytes().any(|b| b.is_ascii_lowercase());
            let code = !m[1].is_empty() || m.get(3).is_some() || word.trim_matches('_').contains('_') || camel;
            if !code || known.contains(word) || seen.len() >= MAX_SYMBOLS || !seen.insert(word.to_string()) {
                continue;
            }
            let shareable: HashSet<&str> = self.all.iter().map(String::as_str).collect();
            let keyword = "fn|struct|enum|trait|type|union|static|const|let|var|def|class|function|interface|func|macro_rules!";
            let pattern = format!(r"(^|[^A-Za-z0-9_])({keyword})[[:space:]]+{word}([^A-Za-z0-9_]|$)");
            let defined: Vec<(String, usize)> = self
                .grep(root, &["-n", "-E", "-e", &pattern])
                .iter()
                .filter_map(|l| {
                    let mut parts = l.split('\0');
                    Some((parts.next()?.to_string(), parts.next()?.split(':').next()?.parse().ok()?))
                })
                .filter(|(path, _)| shareable.contains(path.as_str()))
                .take(MAX_SYMBOLS)
                .collect();
            if defined.is_empty() {
                continue;
            }
            let users = self.grep(root, &["-l", "-w", "-F", "-e", word]).join("\n");
            let mut users: Vec<&str> = users.split('\0').map(str::trim).filter(|f| shareable.contains(f)).collect();
            let home = defined[0].0.rsplit_once('/').map_or("", |(d, _)| d);
            users.sort_by_key(|f| (!f.starts_with(home), f.to_string()));
            let users: Vec<String> = users.into_iter().take(6).map(str::to_string).collect();
            for (path, line) in &defined {
                self.add(path, PRIMARY, format!("định nghĩa {word}"), Some(*line));
            }
            for path in users.iter().filter(|u| !defined.iter().any(|(d, _)| d == *u)) {
                self.add(path, 40, format!("dùng {word}"), None);
            }
        }
    }

    fn primary(&self) -> Vec<String> {
        self.found.iter().filter(|(_, f)| f.score >= PRIMARY).map(|(p, _)| p.clone()).collect()
    }

    /// Files a primary file imports, one step away. Only imports that resolve to a tracked file count.
    fn imports(&mut self, root: &Root) {
        for path in self.primary().into_iter().take(8) {
            let Ok((text, _)) = shareable(root, &path) else { continue };
            let mut targets = import_targets(&path, &text);
            targets.retain(|t| *t != path);
            let hits: Vec<String> = self.all.iter().filter(|f| targets.contains(f.as_str())).take(8).cloned().collect();
            for hit in hits {
                self.add(&hit, 50, format!("{} import", name(&path)), None);
            }
        }
    }

    fn importers(&mut self, root: &Path) {
        for path in self.primary().into_iter().take(4) {
            let (stem, ext) = (stem(&path).to_string(), extension(&path).to_string());
            if stem.len() < 3 || ext.is_empty() || !stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                continue;
            }
            let pattern = format!(
                r"(^|[^A-Za-z0-9_])(import|from|use|mod|require)([^A-Za-z0-9_].*[^A-Za-z0-9_]|[^A-Za-z0-9_]){stem}([^A-Za-z0-9_]|$)"
            );
            let out = self.grep(root, &["-l", "-E", "-e", &pattern, "--", &format!("*.{ext}")]).join("\n");
            let hits: Vec<String> =
                self.all.iter().filter(|f| **f != path && out.split('\0').any(|o| o == f.as_str())).take(4).cloned().collect();
            for hit in hits {
                self.add(&hit, 35, format!("gọi {}", name(&path)), None);
            }
        }
    }

    fn tests(&mut self) {
        for path in self.primary() {
            let stem = stem(&path).to_ascii_lowercase();
            let hits: Vec<String> = self.all.iter().filter(|f| **f != path && tests_stem(f, &stem)).take(4).cloned().collect();
            for hit in hits {
                self.add(&hit, 60, format!("test của {}", name(&path)), None);
            }
        }
    }

    fn background(&mut self, root: &Path, trace: bool) {
        for path in self
            .all
            .iter()
            .filter(|f| !f.contains('/') && f.to_ascii_lowercase().starts_with("readme"))
            .cloned()
            .collect::<Vec<_>>()
        {
            self.add(&path, 10, "README", None);
        }
        // A compiler error is often about how the package is set up.
        if trace {
            for path in self.primary() {
                let mut dir = path.as_str();
                while let Some(parent) = dir.rsplit_once('/').map(|(d, _)| d).or((!dir.is_empty()).then_some("")) {
                    dir = parent;
                    let at = |file: &str| if dir.is_empty() { file.to_string() } else { format!("{dir}/{file}") };
                    let manifest = ["Cargo.toml", "package.json", "pyproject.toml", "go.mod"].map(at);
                    if let Some(hit) = manifest.into_iter().find(|m| self.all.contains(m)) {
                        self.add(&hit, 20, "manifest gần nhất", None);
                        break;
                    }
                }
            }
        }
        // Work in progress moves a related file up. It is no reason to send a file nothing else points at.
        let changed = git(root, &["diff", "--name-only", "-z", "HEAD", "--"]).unwrap_or_default();
        for path in String::from_utf8_lossy(&changed).split('\0') {
            if let Some(found) = self.found.get_mut(path) {
                found.score += 5;
                found.reasons.insert("đang sửa dở ở repo gốc, gói lấy bản đã commit".into());
            }
        }
    }
}

/// `stem` between word boundaries in the name of a test file.
pub fn tests_stem(path: &str, stem: &str) -> bool {
    let name = name(path).to_ascii_lowercase();
    if stem.is_empty() || !(name.contains("test") || name.contains("spec")) {
        return false;
    }
    name.match_indices(stem).any(|(i, _)| {
        let (before, after) = (&name[..i], &name[i + stem.len()..]);
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        (edge(before.chars().next_back()) || before.ends_with("test"))
            && (edge(after.chars().next()) || after.starts_with("test"))
    })
}

/// Candidate repository paths for the imports in one file. Wrong guesses are harmless: they match no tracked file.
fn import_targets(path: &str, text: &str) -> HashSet<String> {
    static RUST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?(?:mod\s+(\w+)\s*;|use\s+(crate|super|self)::(\w+)(?:::(\w+))?)")
            .expect("static pattern")
    });
    static SCRIPT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?:from|import|require\()\s*\(?\s*["'](\.{1,2}/[^"']+)["']"#).expect("static pattern"));
    static PYTHON: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\s*(?:from\s+(\.*)([\w.]*)\s+import|import\s+([\w.]+))").expect("static pattern"));
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    let join = |base: &str, rel: &str| -> Option<String> {
        let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
        for part in rel.split('/') {
            match part {
                "" | "." => {}
                ".." => drop(parts.pop()?),
                part => parts.push(part),
            }
        }
        Some(parts.join("/"))
    };
    let mut out = HashSet::new();
    match extension(path) {
        "rs" => {
            let root = path.find("src/").map_or(dir, |i| &path[..i + 3]);
            // The module `a` lives in a.rs, but its children live in a/.
            let own = if matches!(name(path), "mod.rs" | "lib.rs" | "main.rs") {
                dir.to_string()
            } else {
                format!("{dir}/{}", stem(path))
            };
            for m in RUST.captures_iter(text) {
                let (base, modules) = match (m.get(1), m.get(2).map(|k| k.as_str())) {
                    (Some(child), _) => (own.clone(), vec![child.as_str()]),
                    (None, kind) => {
                        let base = match kind {
                            Some("crate") => root.to_string(),
                            Some("super") => own.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_string()),
                            _ => own.clone(),
                        };
                        (base, [m.get(3), m.get(4)].into_iter().flatten().map(|g| g.as_str()).collect())
                    }
                };
                for depth in 1..=modules.len() {
                    if let Some(at) = join(&base, &modules[..depth].join("/")) {
                        out.extend([format!("{at}.rs"), format!("{at}/mod.rs")]);
                    }
                }
            }
        }
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => {
            for m in SCRIPT.captures_iter(text) {
                let Some(at) = join(dir, &m[1]) else { continue };
                // TypeScript imports ./a.js for a.ts.
                let bare =
                    at.strip_suffix(".js").or(at.strip_suffix(".jsx")).or(at.strip_suffix(".mjs")).unwrap_or(&at).to_string();
                for ext in ["ts", "tsx", "js", "jsx", "mjs", "mts"] {
                    out.extend([format!("{bare}.{ext}"), format!("{bare}/index.{ext}")]);
                }
                out.insert(at);
            }
        }
        "py" => {
            for m in PYTHON.captures_iter(text) {
                let dots = m.get(1).map_or(0, |d| d.len());
                let module = m.get(2).or(m.get(3)).map_or("", |g| g.as_str()).replace('.', "/");
                let bases = if dots > 0 {
                    vec![join(dir, &"../".repeat(dots - 1))]
                } else {
                    vec![Some(String::new()), Some(dir.to_string()), Some("src".into())]
                };
                for at in bases.into_iter().flatten().filter_map(|b| join(&b, &module)).filter(|a| !a.is_empty()) {
                    out.extend([format!("{at}.py"), format!("{at}/__init__.py")]);
                }
            }
        }
        _ => {}
    }
    out
}

/// Whole file when it is small, else the lines around what the request points at, else its beginning.
fn window(text: &str, focus: &BTreeSet<usize>, room: usize) -> (Ranges, usize) {
    if text.len() <= WHOLE_FILE.min(room) {
        return (vec![], text.len());
    }
    let lines: Vec<usize> = text.split_inclusive('\n').map(str::len).collect();
    let around = |n: &usize| (n.saturating_sub(AROUND).max(1), (n + AROUND).min(lines.len()));
    let mut ranges = merge(focus.iter().filter(|n| **n <= lines.len()).map(around).collect());
    // Empty would mean the whole file.
    if ranges.is_empty() {
        ranges.push((1, HEAD_LINES.min(lines.len())));
    }
    let bytes = ranges.iter().map(|(a, b)| lines[a - 1..*b].iter().sum::<usize>()).sum();
    (ranges, bytes)
}

pub fn automatic(root: &Path, request: &str) -> Res<Selection> {
    let mut ranking = Ranking { all: tracked(root, &[])?, found: BTreeMap::new() };
    let trace = ranking.mentioned(root, request);
    ranking.symbols(root, request);
    if ranking.primary().is_empty() {
        return err(
            "NEEDS_CONFIRM",
            format!(
                "yêu cầu chưa nêu tệp hay tên hàm nào có trong repo. Thêm --file đường/dẫn (có thể lặp hoặc dùng glob). Repo có {} tệp chia sẻ được",
                ranking.all.len()
            ),
        );
    }
    let dir = Root::open(root)?;
    ranking.imports(&dir);
    ranking.tests();
    ranking.importers(root);
    ranking.background(root, trace);

    let mut order: Vec<(String, Found)> = ranking.found.into_iter().collect();
    order.sort_by(|(a, x), (b, y)| (y.score, a).cmp(&(x.score, b)));
    let (mut selection, mut left) = (Selection::default(), AUTO_BYTES);
    for (path, found) in order {
        if selection.picks.len() == MAX_AUTO {
            selection.skipped.push((path, format!("đã đủ {MAX_AUTO} tệp")));
            continue;
        }
        let text = match shareable(&dir, &path) {
            Ok((text, _)) => text,
            // The user named it, so say why it cannot go. A file ntl added on its own is just left out.
            Err(e) if found.score >= NAMED && e.code != "NOT_FOUND" => return Err(e),
            Err(e) => {
                selection.skipped.push((path, e.message));
                continue;
            }
        };
        let (lines, bytes) = window(&text, &found.focus, left);
        if bytes > left {
            selection.skipped.push((path, format!("vượt ngân sách {} KiB", AUTO_BYTES / 1024)));
            continue;
        }
        left -= bytes;
        selection.picks.push(Pick { path, reasons: found.reasons.into_iter().collect(), lines, bytes });
    }
    Ok(selection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_keeps_whole_lines_around_the_focus() {
        let text = "dòng có dấu 🙂\n".repeat(4000);
        let (ranges, bytes) = window(&text, &BTreeSet::from([100, 120, 3990]), usize::MAX);
        assert_eq!(ranges, [(60, 160), (3950, 4000)]);
        assert_eq!(bytes, (101 + 51) * "dòng có dấu 🙂\n".len());
        assert_eq!(window(&text, &BTreeSet::new(), usize::MAX).0, [(1, HEAD_LINES)]);
        assert_eq!(window("ngắn\n", &BTreeSet::from([1]), 100).0, []);
        // A line past the end comes from an older version of the file.
        assert_eq!(window(&text, &BTreeSet::from([9999]), usize::MAX).0, [(1, HEAD_LINES)]);
    }

    #[test]
    fn test_files_match_on_word_boundaries() {
        assert!(
            tests_stem("tests/test_calc.py", "calc")
                && tests_stem("src/calc.test.ts", "calc")
                && tests_stem("CalcTest.java", "calc")
        );
        assert!(!tests_stem("tests/test_calculator.py", "calc") && !tests_stem("src/calc.py", "calc"));
        assert!(!tests_stem("latest.py", "a"));
    }

    #[test]
    fn imports_resolve_to_repository_paths() {
        let has = |path: &str, text: &str, want: &str| assert!(import_targets(path, text).contains(want), "{path}: {want}");
        has("crates/x/src/a.rs", "use crate::b::C;\n", "crates/x/src/b.rs");
        has("src/main.rs", "mod util;\n", "src/util.rs");
        has("src/a.rs", "    use super::b::{C, D};\n", "src/b.rs");
        has("web/src/a.ts", "import { b } from \"../lib/b.js\"\n", "web/lib/b.ts");
        has("web/a.tsx", "const x = require('./b')\n", "web/b/index.ts");
        has("pkg/a.py", "from .b import c\n", "pkg/b.py");
        has("pkg/sub/a.py", "from ..b import c\n", "pkg/b.py");
        has("tests/test_a.py", "import pkg.b\n", "pkg/b.py");
        assert!(import_targets("a.ts", "import x from \"../../../etc/passwd\"").is_empty());
    }
}
