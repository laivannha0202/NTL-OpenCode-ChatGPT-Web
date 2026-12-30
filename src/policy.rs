//! What may be read, shared or written. Every rule here is independent of anything a model says.
use crate::config::{Project, within};
use crate::util::{Res, err};
use regex::{Regex, RegexSet};
use std::sync::LazyLock;

/// Syntactic check on a repository-relative path. Symlinks are handled at open time by `patch`.
pub fn check_path(rel: &str) -> Res<()> {
    if rel.is_empty() || rel.len() > 512 {
        return err("PATH", "đường dẫn rỗng hoặc quá dài");
    }
    if rel.chars().any(|c| c.is_control() || c == '\\') {
        return err("PATH", "đường dẫn chứa ký tự điều khiển hoặc dấu \\");
    }
    if rel.starts_with('/') {
        return err("PATH", format!("không nhận đường dẫn tuyệt đối: {rel}"));
    }
    for part in rel.split('/') {
        if matches!(part, "" | "." | "..") {
            return err("PATH", format!("đường dẫn không chuẩn hóa: {rel}"));
        }
        if part.eq_ignore_ascii_case(".git") {
            return err("PATH", format!("không được đụng .git: {rel}"));
        }
    }
    Ok(())
}

/// Paths whose content never leaves the machine and never enters the test sandbox.
pub fn is_sensitive(rel: &str) -> bool {
    const DIRS: &[&str] = &[
        ".git",
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".docker",
        "node_modules",
        "target",
        "dist",
        ".venv",
        "secrets",
        ".secrets",
    ];
    const NAMES: &[&str] = &[
        ".npmrc",
        ".pypirc",
        ".netrc",
        ".htpasswd",
        ".git-credentials",
        "auth.json",
        "credentials",
        "credentials.json",
        "token",
        "token.json",
        "tokens.json",
        "secrets.json",
        "secrets.yaml",
        "secrets.yml",
        "secrets.toml",
    ];
    const PREFIXES: &[&str] = &[".env", "id_rsa", "id_ed25519", "id_ecdsa", "id_dsa", "service-account"];
    const SUFFIXES: &[&str] =
        &[".pem", ".key", ".p12", ".pfx", ".kdbx", ".keystore", ".jks", ".db", ".sqlite", ".sqlite3", ".log"];
    let lower = rel.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    lower.split('/').any(|p| DIRS.contains(&p) || p.starts_with(".env"))
        || NAMES.contains(&name)
        || PREFIXES.iter().any(|p| name.starts_with(p))
        || SUFFIXES.iter().any(|s| name.ends_with(s))
}

fn is_test(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    let stem = name.split('.').next().unwrap_or("");
    lower.split('/').rev().skip(1).any(|p| matches!(p, "test" | "tests" | "__tests__" | "spec" | "fixtures"))
        || stem.starts_with("test_")
        || stem.ends_with("_test")
        || name.contains(".test.")
        || name.contains(".spec.")
        || name == "conftest.py"
}

/// Files a patch may never touch: they either carry secrets, run code on the user's side, or grade the patch.
pub fn write_protection(rel: &str, project: &Project) -> Option<&'static str> {
    let first = rel.split('/').next().unwrap_or("");
    let name = rel.rsplit('/').next().unwrap_or("");
    if is_sensitive(rel) {
        Some("tệp nhạy cảm hoặc thư mục sinh ra")
    } else if name.starts_with(".git")
        || matches!(first, ".github" | ".husky" | ".opencode")
        || first.starts_with("opencode.json")
    {
        Some("cấu hình Git, CI, hook hoặc OpenCode")
    } else if project.protect_tests && is_test(rel) {
        Some("test chuẩn, không được sửa để làm xanh kết quả")
    } else if project.protected.iter().any(|p| within(rel, p)) {
        Some("nằm trong danh sách protected của dự án")
    } else {
        None
    }
}

const SECRETS: &[&str] = &[
    r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
    r"\bsk-[A-Za-z0-9_-]{16,}",
    r"\bgh[pousr]_[A-Za-z0-9]{20,}",
    r"\bgithub_pat_[A-Za-z0-9_]{20,}",
    r"\bAKIA[0-9A-Z]{16}\b",
    r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
    r"\bAIza[0-9A-Za-z_-]{30,}",
    r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{5,}",
    r"(?i)\bauthorization\s*:\s*bearer\s+[^\s]{12,}",
    r"://[^/\s:@]+:[^/\s:@]{6,}@",
    r#"(?i)\b[a-z_]*(?:password|passwd|secret|api_?key|access_?token|auth_?token)["']?\s*[:=]\s*["'][^"'\s]{8,}["']"#,
];

/// ASCII word boundaries. The Unicode ones push the engine onto its slowest path as soon as a file holds one
/// non-ASCII letter, which is every file written in Vietnamese.
fn patterns() -> impl Iterator<Item = String> {
    SECRETS.iter().map(|p| p.replace(r"\b", r"(?-u:\b)"))
}

pub fn has_secret(text: &str) -> bool {
    static SET: LazyLock<RegexSet> = LazyLock::new(|| RegexSet::new(patterns()).expect("static patterns"));
    SET.is_match(text)
}

pub fn redact(text: &str) -> String {
    static ALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&patterns().map(|p| format!("(?:{p})")).collect::<Vec<_>>().join("|")).expect("static patterns")
    });
    ALL.replace_all(text, "[ĐÃ CHE]").into_owned()
}

/// Control and bidirectional characters can hide code from a reviewer.
pub fn has_hidden_chars(text: &str) -> bool {
    text.chars().any(|c| {
        (c.is_control() && !matches!(c, '\t' | '\n' | '\r')) || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}
