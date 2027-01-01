//! The first `ntl go` in a repository: what is here, which tests its own files suggest, and what the user would agree
//! to. Nothing from the repository runs, and nothing is saved before the user said yes.
use crate::config::{self, Paths, Project, TestSpec, WritePolicy};
use crate::context;
use crate::util::{Res, err};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

fn text(root: &Path, name: &str) -> Option<String> {
    let path = root.join(name);
    fs::symlink_metadata(&path).ok().filter(|m| m.is_file() && m.len() < 1024 * 1024)?;
    fs::read_to_string(path).ok()
}

/// The directory of the active Rust toolchain, which the sandbox needs when it is not under /usr.
fn rust_toolchain(paths: &Paths) -> Option<PathBuf> {
    let homes = [std::env::var_os("RUSTUP_HOME").map(PathBuf::from), Some(paths.home.join(".rustup"))];
    let home = homes.into_iter().flatten().find(|h| h.join("toolchains").is_dir())?;
    let chosen = fs::read_to_string(home.join("settings.toml")).ok()?;
    let name = chosen.lines().find_map(|l| l.strip_prefix("default_toolchain = "))?.trim_matches('"').to_string();
    let named = home.join("toolchains").join(&name);
    let with_host = home.join("toolchains").join(format!("{name}-{}-unknown-linux-gnu", std::env::consts::ARCH));
    [named, with_host].into_iter().find(|d| d.join("bin/cargo").is_file())
}

/// Commands the manifests of this repository suggest, each with the reason. Only read, never run.
fn tests(paths: &Paths, root: &Path) -> Vec<(TestSpec, &'static str)> {
    let mut found = vec![];
    let mut add = |id: &str, argv: &[&str], ro_binds: Vec<PathBuf>, why| {
        let argv = argv.iter().map(|a| a.to_string()).collect();
        found.push((TestSpec { argv, ro_binds, ..config::parse_test(&format!("{id}=x")).expect("a fixed id") }, why));
    };
    if root.join("Cargo.toml").is_file() {
        let binds = if Path::new("/usr/bin/cargo").exists() { vec![] } else { rust_toolchain(paths).into_iter().collect() };
        add("cargo", &["cargo", "test", "--offline"], binds, "Cargo.toml");
    }
    let script = text(root, "package.json").and_then(|t| serde_json::from_str::<Value>(&t).ok());
    if script.is_some_and(|p| p["scripts"]["test"].as_str().is_some_and(|t| !t.contains("no test specified"))) {
        add("npm", &["npm", "test", "--silent"], vec![], "package.json, scripts.test");
    }
    if root.join("go.mod").is_file() {
        add("go", &["go", "test", "./..."], vec![], "go.mod");
    }
    let pytest = ["pyproject.toml", "pytest.ini", "tox.ini", "setup.cfg"]
        .iter()
        .any(|f| text(root, f).is_some_and(|t| t.contains("pytest")));
    let test_files = |dir: &str| {
        let files = fs::read_dir(root.join(dir)).into_iter().flatten().flatten();
        files.filter_map(|e| e.file_name().into_string().ok()).any(|n| n.starts_with("test_") && n.ends_with(".py"))
    };
    match ["tests", "test", "."].into_iter().find(|d| test_files(d)) {
        Some(_) if pytest => add("pytest", &["python3", "-m", "pytest", "-q"], vec![], "cấu hình pytest"),
        Some(dir) => add("unit", &["python3", "-m", "unittest", "discover", "-s", dir, "-v"], vec![], "tệp test_*.py"),
        None => {}
    }
    found
}

/// What `ntl go` would save for a repository it does not know yet. `agree` gets the whole text.
pub fn first(paths: &Paths, dir: &Path, dry_run: bool, agree: impl FnOnce(&str) -> Res<bool>) -> Res<Option<Project>> {
    let root = config::repo_root(dir)?;
    if paths.home.starts_with(&root) {
        return err("POLICY", "không tin cậy thư mục home hoặc thư mục cha của nó");
    }
    let mut project = Project::new(root.clone());
    let found = tests(paths, &root);
    let shared = context::tracked(&root, &[])?;
    let mut top: Vec<&str> = shared.iter().filter_map(|f| f.split('/').next()).collect();
    top.dedup();
    top.truncate(20);
    let lines: Vec<String> = found.iter().map(|(t, why)| format!("  {}: {}   (theo {why})", t.id, t.argv.join(" "))).collect();
    let scope = format!(
        "Repo mới với ntl: {}\nHồ sơ tài khoản: {}\n\nNếu đồng ý:\n\
         - ChatGPT Web được đọc từng phần, khi cần, trong {} tệp đã commit: {}. Không gồm .env, khóa, credential, tệp chưa commit.\n\
         - ChatGPT tự sửa mã và chạy test trong một worktree riêng, không hỏi từng bước. Cây chính chỉ đổi khi bạn gõ /ntl-take. \
         Muốn duyệt từng bản vá: ntl init --write ask\n\
         - Test được phép chạy trong sandbox không mạng, đề xuất từ manifest, chưa chạy lần nào:\n{}",
        root.display(),
        paths.profile,
        shared.len(),
        top.join(", "),
        if lines.is_empty() {
            "  (không nhận ra. Thêm sau bằng: ntl init --test 'id=lệnh')".into()
        } else {
            lines.join("\n")
        }
    );
    if dry_run {
        println!("{scope}\n\nChưa lưu gì, chưa gửi gì.");
        return Ok(None);
    }
    if !agree(&format!("{scope}\n\nĐồng ý"))? {
        return err(
            "NEEDS_CONFIRM",
            format!("{scope}\n\nChưa đồng ý nên chưa lưu gì. Chạy lại ntl go trong terminal để trả lời"),
        );
    }
    project.tests = found.into_iter().map(|(t, _)| t).collect();
    project.write_policy = WritePolicy::Auto;
    project.share_acknowledged = true;
    project.save(paths)?;
    Ok(Some(project))
}
