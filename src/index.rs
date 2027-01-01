//! Where the names of a worktree are defined, used and tested.
//!
//! Symbols are cached by Git blob id, so a rename, a deletion, a branch switch or a second worktree is right by
//! construction and only content never seen before is parsed. A file whose working copy differs from its index entry,
//! such as one a patch just changed, is parsed from disk every time and never cached.
use crate::config::Paths;
use crate::context::{ignored, shareable};
use crate::patch::Root;
use crate::policy;
use crate::select;
use crate::util::{Res, atomic_write, clip, err, git, io, private_dir, sha256};
use regex::Regex;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::LazyLock;

/// A cache written by another version is rebuilt, because the patterns or the secret rules may have changed.
const HEADER: &str = concat!("ntl-index 2 ", env!("CARGO_PKG_VERSION"), " ");
/// Symbols of content that none of the last few trees holds are dropped. One bit per tree in an entry's mask.
const TREES: usize = 4;
const MAX_NAME: usize = 128;
const MAX_LIMIT: usize = 50;

/// What `context::tracked` accepts, for a path Git already knows to be a regular file.
fn listed(path: &str) -> bool {
    policy::check_path(path).is_ok() && !policy::is_sensitive(path)
}

/// Tracked files whose working copy holds `text`, in the order Git lists them. Git reads the files with every core,
/// so a caller only has to open the few that can answer.
pub fn grep_files(worktree: &Path, text: &str, word: bool) -> Res<Vec<String>> {
    grep_visible(worktree, text, word, &ignored(worktree, &[])?)
}

fn grep_visible(worktree: &Path, text: &str, word: bool, excluded: &HashSet<String>) -> Res<Vec<String>> {
    let mut args = vec!["grep", "--threads", "8", "--no-recurse-submodules", "-l", "-z", "-F"];
    if word {
        args.push("-w");
    }
    args.extend(["-e", text, "--"]);
    let out = match git(worktree, &args) {
        Ok(out) => out,
        // Exit code 1, with nothing said, means no match.
        Err(e) if e.message == "git grep: " => vec![],
        Err(e) => return Err(e),
    };
    Ok(out
        .split(|b| *b == 0)
        .filter_map(|p| std::str::from_utf8(p).ok())
        .filter(|p| listed(p) && !excluded.contains(*p))
        .map(str::to_string)
        .collect())
}

/// The parser a path gets. `""` has no extension and may be a shell script; `None` is never read.
fn language(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some((_, extension)) = name.rsplit_once('.') else { return Some("") };
    Some(match extension {
        "rs" => "rs",
        "py" | "pyi" => "py",
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => "js",
        "go" => "go",
        "java" => "java",
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "c",
        "sh" | "bash" | "zsh" => "sh",
        _ => return None,
    })
}

/// Each pattern captures `name`, and `kind` unless the kind is fixed beside it.
type Patterns = Vec<(Regex, &'static str)>;

fn compile(patterns: &[(&str, &'static str)]) -> Patterns {
    patterns.iter().map(|(p, kind)| (Regex::new(&format!("(?m){p}")).expect("static pattern"), *kind)).collect()
}

/// `type name(...) {` or a parameter list that goes on: a method of Java or C++.
const METHOD: &str = r"^[ \t]+(?:(?:public|protected|private|static|final|abstract|synchronized|native|default|virtual|inline|constexpr|explicit)[ \t]+)*(?:<[^>\n]+>[ \t]+)?[A-Za-z_][\w.:]*(?:<[^;=()\n]*>)?(?:\[\]|[*&])*[ \t]+[*&]*(?P<name>\w+)[ \t]*\((?:[^;{}\n]*\)[ \t]*(?:const[ \t]*|noexcept[ \t]*|override[ \t]*|throws[ \t][^;{\n]*)*\{|[^;{}()\n]*,[ \t]*$)";

static RUST: LazyLock<Patterns> = LazyLock::new(|| {
    compile(&[(
        r#"^[ \t]*(?:pub(?:\([^)\n]*\))?[ \t]+)?(?:(?:default|const|async|unsafe|extern(?:[ \t]+"[^"\n]*")?)[ \t]+)*(?P<kind>fn|struct|enum|trait|type|union|static|const|mod|macro_rules!)[ \t]+(?:mut[ \t]+)?(?P<name>[A-Za-z_]\w*)"#,
        "",
    )])
});
static PYTHON: LazyLock<Patterns> = LazyLock::new(|| {
    compile(&[
        (r"^[ \t]*(?:async[ \t]+)?(?P<kind>def|class)[ \t]+(?P<name>\w+)", ""),
        (r"^(?P<name>[A-Z_][A-Z0-9_]+)[ \t]*(?::[^=\n]+)?=(?:[^=]|$)", "const"),
    ])
});
static SCRIPT: LazyLock<Patterns> = LazyLock::new(|| {
    compile(&[
        (
            r"^[ \t]*(?:export[ \t]+)?(?:default[ \t]+)?(?:declare[ \t]+)?(?:abstract[ \t]+)?(?:async[ \t]+)?(?:const[ \t]+)?(?P<kind>function|class|interface|type|enum|namespace)(?:[ \t]*\*[ \t]*|[ \t]+)(?P<name>[A-Za-z_$][\w$]*)",
            "",
        ),
        // Top level, or a function kept in a local.
        (r"^(?:export[ \t]+)?(?:declare[ \t]+)?(?P<kind>const|let|var)[ \t]+(?P<name>[A-Za-z_$][\w$]*)", ""),
        (
            r"^[ \t]+(?:export[ \t]+)?(?P<kind>const|let|var)[ \t]+(?P<name>[A-Za-z_$][\w$]*)[^=\n]*=[ \t]*(?:async[ \t]+)?(?:function\b|\([^()\n]*\)[^=\n]*=>|[A-Za-z_$][\w$]*[ \t]*=>)",
            "",
        ),
        (
            r"^[ \t]+(?:(?:public|private|protected|static|async|readonly|override|get|set)[ \t]+)*\*?(?P<name>#?[A-Za-z_$][\w$]*)[ \t]*(?:<[^>\n]*>)?\([^;\n]*\)[ \t]*(?::[^;{\n=]+)?\{",
            "method",
        ),
    ])
});
static GO: LazyLock<Patterns> = LazyLock::new(|| {
    compile(&[
        (r"^func[ \t]+(?:\([^)\n]*\)[ \t]*)?(?P<name>\w+)", "func"),
        (r"^(?P<kind>type|var|const)[ \t]+(?P<name>\w+)", ""),
        (r"^[ \t]+(?P<name>\w+)(?:\[[^\]\n]*\])?[ \t]+(?P<kind>struct|interface)\b", ""),
    ])
});
static JAVA: LazyLock<Patterns> = LazyLock::new(|| {
    compile(&[
        (
            r"^[ \t]*(?:(?:public|protected|private|static|final|abstract|sealed|non-sealed|strictfp)[ \t]+)*(?P<kind>class|interface|enum|record|@interface)[ \t]+(?P<name>\w+)",
            "",
        ),
        (METHOD, "method"),
    ])
});
static C: LazyLock<Patterns> = LazyLock::new(|| {
    compile(&[
        (
            r"^[ \t]*(?:typedef[ \t]+)?(?P<kind>struct|class|enum|union|namespace)[ \t]+(?P<name>\w+)[ \t]*(?:final[ \t]*)?(?::[^;{\n]*)?(?:\{|$)",
            "",
        ),
        (r"^[ \t]*#[ \t]*(?P<kind>define)[ \t]+(?P<name>\w+)", ""),
        (r"^\}[ \t]*(?P<name>\w+)[ \t]*;", "typedef"),
        // A function at the left margin. A line ending in `;` only declares or calls.
        (r"^[A-Za-z_][\w:<>,*& \t\[\]]*?[ \t*&](?:\w+::)*(?P<name>~?\w+)[ \t]*\([^;{\n]*(?:\{[^\n]*)?$", "function"),
        (METHOD, "method"),
    ])
});
static SHELL: LazyLock<Patterns> = LazyLock::new(|| {
    compile(&[
        (r"^[ \t]*function[ \t]+(?P<name>[\w:.-]+)", "function"),
        (r"^[ \t]*(?P<name>[\w:.-]+)[ \t]*\([ \t]*\)", "function"),
    ])
});

/// Statements that look like a definition to a line pattern.
const NOT_NAMES: &[&str] =
    &["if", "for", "while", "switch", "catch", "return", "else", "new", "sizeof", "function", "do", "with"];

/// One `kind\tline\tname` line per definition, in file order.
fn symbols(language: &str, text: &str) -> String {
    let patterns = match language {
        "rs" => &RUST,
        "py" => &PYTHON,
        "js" => &SCRIPT,
        "go" => &GO,
        "java" => &JAVA,
        "c" => &C,
        "sh" => &SHELL,
        _ if text.starts_with("#!") && text.lines().next().is_some_and(|l| l.contains("sh")) => &SHELL,
        _ => return String::new(),
    };
    let mut found: Vec<(usize, &str, &str)> = vec![];
    for (pattern, fixed) in patterns.iter() {
        let (mut line, mut at) = (1, 0);
        for m in pattern.captures_iter(text) {
            let name = m.name("name").expect("every pattern names");
            line += text.as_bytes()[at..name.start()].iter().filter(|b| **b == b'\n').count();
            at = name.start();
            let kind = m.name("kind").map_or(*fixed, |k| k.as_str());
            if !NOT_NAMES.contains(&name.as_str()) && name.len() <= MAX_NAME {
                found.push((line, name.as_str(), kind));
            }
        }
    }
    // Two patterns may see the same definition; the first one names its kind.
    found.sort_by_key(|(line, name, _)| (*line, *name));
    found.dedup_by_key(|(line, name, _)| (*line, *name));
    use std::fmt::Write;
    let mut result = String::new();
    for (line, name, kind) in found {
        writeln!(result, "{kind}\t{line}\t{name}").expect("writing to a string");
    }
    result
}

/// Symbols of one file, or `None` when it could not be read this time and nothing should be remembered.
fn parse(root: &Root, path: &str, language: &str) -> Option<String> {
    match shareable(root, path) {
        Ok((text, _)) => Some(symbols(language, &text)),
        // Secrets, binaries and large files stay out for as long as they have this content.
        Err(e) if matches!(e.code, "SECRET" | "POLICY" | "LIMIT") => Some(String::new()),
        Err(_) => None,
    }
}

fn parse_all(worktree: &Path, files: &[(&str, &str)]) -> Res<Vec<Option<String>>> {
    if files.is_empty() {
        return Ok(vec![]);
    }
    let root = Root::open(worktree)?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let part = files.len().div_ceil(threads).max(32);
    let run = |part: &[(&str, &str)]| part.iter().map(|(path, lang)| parse(&root, path, lang)).collect::<Vec<_>>();
    if files.len() <= part {
        return Ok(run(files));
    }
    Ok(std::thread::scope(|scope| {
        let workers: Vec<_> = files.chunks(part).map(|part| scope.spawn(move || run(part))).collect();
        workers.into_iter().flat_map(|w| w.join().expect("parse does not panic")).collect()
    }))
}

#[derive(Default)]
struct Cache<'a> {
    /// Oldest first.
    trees: Vec<&'a str>,
    /// `blob.language` -> (trees that hold it, symbol lines).
    entries: HashMap<Cow<'a, str>, (u8, Cow<'a, str>)>,
}

/// An empty cache when the file is absent, damaged or from another version.
fn load(file: &str) -> Cache<'_> {
    let mut cache = Cache::default();
    let Some((checksum, body)) = file.strip_prefix(HEADER).and_then(|f| f.split_once('\n')) else { return cache };
    if sha256(body.as_bytes()) != checksum {
        return cache;
    }
    let mut parts = body.split("\n@");
    cache.trees = parts.next().unwrap_or("").lines().filter_map(|l| l.strip_prefix("T ")).take(TREES).collect();
    for part in parts {
        let (head, symbols) = part.split_once('\n').unwrap_or((part, ""));
        if let Some((mask, key)) = head.split_once(' ')
            && let Ok(mask) = mask.parse()
        {
            cache.entries.insert(key.into(), (mask, symbols.into()));
        }
    }
    cache
}

impl<'a> Cache<'a> {
    fn store(&self, path: &Path) -> Res<()> {
        let mut body = String::new();
        self.trees.iter().for_each(|t| body.extend(["T ", t, "\n"]));
        for (key, (mask, symbols)) in &self.entries {
            // Every entry starts after a newline, and its symbol lines lose theirs to the next separator.
            body.extend(["\n@", &mask.to_string(), " ", key, "\n", symbols.trim_end_matches('\n')]);
        }
        atomic_write(path, format!("{HEADER}{}\n{body}", sha256(body.as_bytes())).as_bytes(), 0o600)
    }

    /// Marks what `tree` holds when the tree or one of its cached entries is new.
    fn remember<'k>(&mut self, tree: &'a str, keys: impl Iterator<Item = &'k str>) {
        let known = self.trees.iter().position(|t| *t == tree);
        if known.is_none() {
            if self.trees.len() == TREES {
                self.trees.remove(0);
                self.entries.values_mut().for_each(|(mask, _)| *mask >>= 1);
            }
            self.trees.push(tree);
        }
        let bit = 1 << known.unwrap_or(self.trees.len() - 1);
        for key in keys {
            if let Some((mask, _)) = self.entries.get_mut(key) {
                *mask |= bit;
            }
        }
    }
}

struct File<'a> {
    path: &'a str,
    stat_untrusted: bool,
    /// `blob.language`, for files that have a parser.
    key: Option<(String, &'static str)>,
}

/// `ls-files -v --stage -z`: Git labels entries hidden from its normal working-file diff.
fn files<'a>(listing: &'a [u8], excluded: &HashSet<String>) -> Vec<File<'a>> {
    listing
        .split(|b| *b == 0)
        .filter_map(|entry| {
            let (meta, path) = std::str::from_utf8(entry).ok()?.split_once('\t')?;
            let (flag, meta) = meta.split_once(' ')?;
            let (mode, meta) = meta.split_once(' ')?;
            let (blob, stage) = meta.split_once(' ')?;
            (mode.starts_with("100") && stage == "0" && listed(path) && !excluded.contains(path)).then(|| File {
                path,
                stat_untrusted: flag != "H",
                key: language(path).map(|lang| (format!("{blob}.{lang}"), lang)),
            })
        })
        .collect()
}

const LISTING: &[&str] = &["ls-files", "-v", "-z", "--stage", "--"];

/// Paths whose working copy is not what the index holds.
fn modified(worktree: &Path) -> Res<HashSet<String>> {
    let out = git(worktree, &["diff", "--name-only", "-z", "--no-ext-diff", "--no-renames", "--ignore-submodules", "--"])?;
    Ok(out.split(|b| *b == 0).filter_map(|p| std::str::from_utf8(p).ok()).map(str::to_string).collect())
}

/// How a symbol's name matches the query: exact, then ignoring case, then as a prefix.
fn rank(name: &str, query: &str) -> Option<usize> {
    if name == query {
        Some(0)
    } else if name.eq_ignore_ascii_case(query) {
        Some(1)
    } else {
        name.as_bytes().get(..query.len()).is_some_and(|p| p.eq_ignore_ascii_case(query.as_bytes())).then_some(2)
    }
}

struct Definition<'a> {
    rank: usize,
    path: &'a str,
    line: usize,
    kind: String,
}

struct Scan<'a> {
    definitions: Vec<Definition<'a>>,
    parsed: usize,
    indexed: usize,
}

/// Brings the cache up to date with the worktree and collects the definitions that match `name`.
fn scan<'a>(paths: &Paths, workspace_id: &str, worktree: &Path, listing: &[u8], files: &[File<'a>], name: &str) -> Res<Scan<'a>> {
    let dir = paths.cache.join("index");
    private_dir(&dir)?;
    // One builder at a time: a second caller waits, then finds the work done.
    let lock_path = paths.state.join("locks").join(format!("index-{workspace_id}.lock"));
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(io(lock_path.display()))?;
    lock.lock().map_err(io(lock_path.display()))?;

    let cache_path = dir.join(workspace_id);
    let saved = fs::read(&cache_path).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
    let (mut cache, dirty) = std::thread::scope(|scope| {
        // Git compares the files while the cache is checked and read.
        let dirty = scope.spawn(|| modified(worktree));
        (load(&saved), dirty.join().expect("git does not panic"))
    });
    let dirty = dirty?;

    // One file per unknown blob, and every modified file.
    let (mut wanted, mut asked) = (vec![], HashSet::new());
    for file in files {
        let Some((key, lang)) = &file.key else { continue };
        let changed = file.stat_untrusted || dirty.contains(file.path);
        if changed || (!cache.entries.contains_key(key.as_str()) && asked.insert(key.as_str())) {
            wanted.push((file.path, *lang, (!changed).then_some(key.as_str())));
        }
    }
    let results = parse_all(worktree, &wanted.iter().map(|(path, lang, _)| (*path, *lang)).collect::<Vec<_>>())?;
    let (mut fresh, mut own) = (vec![], HashMap::new());
    for ((path, _, key), symbols) in wanted.iter().zip(results) {
        let Some(symbols) = symbols else { continue };
        match key {
            Some(key) => fresh.push((*path, *key, symbols)),
            None => drop(own.insert(*path, symbols)),
        }
    }
    // A file may have changed while it was read. What was read then must not be remembered under the old blob.
    let settled = !fresh.is_empty() && git(worktree, LISTING)? == listing;
    let changed_since = if fresh.is_empty() { HashSet::new() } else { modified(worktree)? };
    let mut added = false;
    for (path, key, symbols) in fresh {
        if settled && !changed_since.contains(path) {
            cache.entries.insert(key.to_string().into(), (0, symbols.into()));
            added = true;
        } else {
            own.insert(path, symbols);
        }
    }
    let tree = sha256(listing);
    let key = &tree[..16];
    if added || !cache.trees.contains(&key) {
        cache.remember(key, files.iter().filter_map(|f| f.key.as_ref().map(|(k, _)| k.as_str())));
        cache.entries.retain(|_, (mask, _)| *mask != 0);
        cache.store(&cache_path)?;
    }

    let mut definitions = vec![];
    let mut indexed = 0;
    for file in files {
        let Some((key, _)) = &file.key else { continue };
        let symbols = own.get(file.path).map(String::as_str).or_else(|| {
            // A modified file that could not be read has no symbols; its committed ones would be wrong.
            (!file.stat_untrusted && !dirty.contains(file.path))
                .then(|| cache.entries.get(key.as_str()).map(|(_, s)| s.as_ref()))
                .flatten()
        });
        let Some(symbols) = symbols else { continue };
        indexed += 1;
        for symbol in symbols.lines() {
            let mut fields = symbol.split('\t');
            let (Some(kind), Some(line), Some(found)) = (fields.next(), fields.next(), fields.next()) else { continue };
            let Some(rank) = rank(found, name) else { continue };
            let Ok(line) = line.parse() else { continue };
            definitions.push(Definition { rank, path: file.path, line, kind: kind.into() });
        }
    }
    // Stable, so paths and lines keep their order within a rank.
    definitions.sort_by_key(|d| d.rank);
    Ok(Scan { definitions, parsed: wanted.len(), indexed })
}

/// `word` with no letter, digit or `_` on either side, as `git grep -w` reads it.
fn has_word(line: &str, word: &str) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    line.match_indices(word).any(|(i, _)| !part(line[..i].chars().next_back()) && !part(line[i + word.len()..].chars().next()))
}

fn looks_like_test(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let (dirs, name) = lower.rsplit_once('/').unwrap_or(("", &lower));
    name.contains("test")
        || name.contains(".spec.")
        || dirs.split('/').any(|d| matches!(d, "test" | "tests" | "__tests__" | "spec"))
}

/// The shareable text of each file, read once. `None` for a file that must stay on this machine.
struct Texts<'a> {
    root: Root,
    read: HashMap<&'a str, Option<(String, String)>>,
}

impl<'a> Texts<'a> {
    fn get(&mut self, path: &'a str) -> Option<&(String, String)> {
        if self.read.len() == 8 && !self.read.contains_key(path) {
            self.read.clear();
        }
        self.read.entry(path).or_insert_with(|| shareable(&self.root, path).ok()).as_ref()
    }
}

/// Definitions of `name`, the lines that use it and the tests likely to cover it, at most `limit` of each.
/// Every hit carries the sha256 of the file as it is now, which is what a patch must name.
pub fn find(paths: &Paths, workspace_id: &str, worktree: &Path, name: &str, limit: usize) -> Res<Value> {
    if name.is_empty() || name.len() > MAX_NAME || name.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return err("SCHEMA", format!("name cần là một tên, 1 đến {MAX_NAME} byte, không có khoảng trắng"));
    }
    let limit = limit.clamp(1, MAX_LIMIT);
    let excluded = ignored(worktree, &[])?;
    let listing = git(worktree, LISTING)?;
    let (tracked, scanned, mentions) = std::thread::scope(|scope| {
        let mentions = scope.spawn(|| grep_visible(worktree, name, true, &excluded));
        let tracked = files(&listing, &excluded);
        let scanned = scan(paths, workspace_id, worktree, &listing, &tracked, name);
        (tracked, scanned, mentions.join().expect("git does not panic"))
    });
    let (Scan { definitions, parsed, indexed }, mentions) = (scanned?, mentions?);
    let mut texts = Texts { root: Root::open(worktree)?, read: HashMap::new() };
    let mut truncated = false;

    let mut defined = vec![];
    for d in &definitions {
        if defined.len() == limit {
            truncated = true;
            break;
        }
        let Some((text, hash)) = texts.get(d.path) else { continue };
        let Some(line) = text.lines().nth(d.line - 1) else { continue };
        let matched = ["exact", "case", "prefix"][d.rank];
        defined.push(json!({"path": d.path, "line": d.line, "kind": d.kind, "match": matched,
            "text": clip(line.trim_end(), 240), "sha256": hash}));
    }

    let exact: HashSet<(&str, usize)> = definitions.iter().filter(|d| d.rank == 0).map(|d| (d.path, d.line)).collect();
    let mut users = vec![];
    'files: for path in &mentions {
        let Some((text, hash)) = texts.get(path) else { continue };
        for (i, line) in text.lines().enumerate().filter(|(_, l)| has_word(l, name)) {
            if exact.contains(&(path.as_str(), i + 1)) {
                continue;
            }
            if users.len() == limit {
                truncated = true;
                break 'files;
            }
            users.push(json!({"path": path, "line": i + 1, "text": clip(line.trim_end(), 240), "sha256": hash}));
        }
    }

    // A test that says the name, then tests named after a file that defines it.
    let stems: HashSet<String> = definitions
        .iter()
        .filter(|d| d.rank < 2)
        .map(|d| d.path.rsplit('/').next().unwrap_or(d.path).split('.').next().unwrap_or("").to_ascii_lowercase())
        .collect();
    let by_word = mentions.iter().map(String::as_str).filter(|p| looks_like_test(p));
    let by_name = tracked.iter().map(|f| f.path).filter(|p| stems.iter().any(|s| select::tests_stem(p, s)));
    let (mut tests, mut seen) = (vec![], HashSet::new());
    for path in by_word.chain(by_name) {
        if !seen.insert(path) {
            continue;
        }
        if tests.len() == limit {
            truncated = true;
            break;
        }
        if let Some((_, hash)) = texts.get(path) {
            tests.push(json!({"path": path, "sha256": hash}));
        }
    }
    Ok(json!({"name": name, "definitions": defined, "users": users, "tests": tests, "truncated": truncated,
        "files_indexed": indexed, "files_parsed": parsed}))
}
