//! XDG locations and the per-project trust record. The record lives outside the repository, so no
//! patch can change which root is trusted, which tests exist, or whether writes need approval.
use crate::util::{Res, atomic_write, err, git_text, io, private_dir, sha256};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
    /// Only the browser profile lives here. Created on first use.
    pub data: PathBuf,
    pub opencode: PathBuf,
    pub home: PathBuf,
    /// Which account profile these belong to. `default` uses the directories every version before 0.6 used.
    pub profile: String,
}

pub const DEFAULT_PROFILE: &str = "default";

/// The profile the user chose last, unless this process was told another one.
fn active_profile(config: &Path) -> String {
    let told = std::env::var("NTL_PROFILE").ok().filter(|p| valid_profile(p));
    let chosen = || std::fs::read_to_string(config.join("active-profile")).ok().map(|p| p.trim().to_string());
    told.or_else(|| chosen().filter(|p| valid_profile(p))).unwrap_or_else(|| DEFAULT_PROFILE.into())
}

/// Profile ids are made by ntl. The names users give them are only labels.
pub fn valid_profile(id: &str) -> bool {
    id == DEFAULT_PROFILE || (id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Paths {
    /// `ntl open` points XDG_* at a private OpenCode profile. These carry the real locations to the `ntl` it spawns.
    pub fn inherited(&self) -> [(&'static str, &OsStr); 5] {
        // <base>/ntl, or <base>/ntl/profiles/<id>.
        let up = if self.profile == DEFAULT_PROFILE { 1 } else { 3 };
        fn at(path: &Path, up: usize) -> &OsStr {
            path.ancestors().nth(up).expect("made by for_profile").as_os_str()
        }
        [
            ("NTL_XDG_CONFIG_HOME", at(&self.config, up)),
            ("NTL_XDG_STATE_HOME", at(&self.state, up)),
            ("NTL_XDG_CACHE_HOME", at(&self.cache, up)),
            ("NTL_XDG_DATA_HOME", at(&self.data, up)),
            ("NTL_PROFILE", self.profile.as_ref()),
        ]
    }

    /// The directories of the default profile, which also hold what all profiles share.
    pub fn shared(&self) -> Self {
        self.for_profile(DEFAULT_PROFILE)
    }

    pub fn for_profile(&self, id: &str) -> Self {
        let up = if self.profile == DEFAULT_PROFILE { 0 } else { 2 };
        let at = |path: &Path| {
            let shared = path.ancestors().nth(up).expect("made by for_profile");
            if id == DEFAULT_PROFILE { shared.to_path_buf() } else { shared.join("profiles").join(id) }
        };
        Self {
            config: at(&self.config),
            state: at(&self.state),
            cache: at(&self.cache),
            data: at(&self.data),
            opencode: self.opencode.clone(),
            home: self.home.clone(),
            profile: id.into(),
        }
    }

    pub fn load() -> Res<Self> {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()) else {
            return err("IO", "HOME không hợp lệ");
        };
        let dir = |var: &str, fallback: &str| {
            [format!("NTL_{var}"), var.to_string()]
                .iter()
                .find_map(|v| std::env::var_os(v).map(PathBuf::from).filter(|p| p.is_absolute()))
                .unwrap_or_else(|| home.join(fallback))
        };
        let config = dir("XDG_CONFIG_HOME", ".config");
        let profile = active_profile(&config.join("ntl"));
        let shared = Self {
            opencode: config.join("opencode"),
            config: config.join("ntl"),
            state: dir("XDG_STATE_HOME", ".local/state").join("ntl"),
            cache: dir("XDG_CACHE_HOME", ".cache").join("ntl"),
            data: dir("XDG_DATA_HOME", ".local/share").join("ntl"),
            home,
            profile: DEFAULT_PROFILE.into(),
        };
        Ok(shared.for_profile(&profile))
    }

    pub fn ensure(&self) -> Res<()> {
        for dir in [&self.config, &self.state, &self.cache] {
            private_dir(dir)?;
        }
        for dir in ["tasks", "worktrees", "locks"] {
            private_dir(&self.state.join(dir))?;
        }
        private_dir(&self.config.join("projects"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum WritePolicy {
    /// Every MCP patch waits for `ntl approve <hash>`.
    Ask,
    /// MCP patches may be applied inside the task worktree without a local prompt.
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum WebMode {
    Auto,
    Think,
}

impl WebMode {
    pub const ALL: [Self; 2] = [Self::Auto, Self::Think];

    pub fn name(self) -> &'static str {
        if self == Self::Auto { "auto" } else { "think" }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestSpec {
    pub id: String,
    pub argv: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_s: u64,
    /// Extra read-only directories the sandbox may see, for example a toolchain outside /usr.
    #[serde(default)]
    pub ro_binds: Vec<PathBuf>,
    /// A build cache outside the repository. Each run gets its own copy at /cache, so a test cannot poison the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warm: Option<PathBuf>,
}

fn default_timeout() -> u64 {
    120
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub schema_version: u32,
    pub workspace_id: String,
    pub root: PathBuf,
    pub write_policy: WritePolicy,
    pub protect_tests: bool,
    pub protected: Vec<String>,
    pub tests: Vec<TestSpec>,
    pub max_rounds: u32,
    pub task_ttl_s: u64,
    pub share_acknowledged: bool,
    pub last_mode: Option<WebMode>,
    /// With `write_policy: auto`, only these files or directories skip local approval. Empty means the whole worktree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_paths: Vec<String>,
}

impl Project {
    pub fn new(root: PathBuf) -> Self {
        Self {
            schema_version: 1,
            workspace_id: workspace_id(&root),
            root,
            write_policy: WritePolicy::Ask,
            protect_tests: true,
            protected: vec![],
            tests: vec![],
            max_rounds: 3,
            task_ttl_s: 4 * 3600,
            share_acknowledged: false,
            last_mode: None,
            auto_paths: vec![],
        }
    }

    pub fn file(paths: &Paths, id: &str) -> PathBuf {
        paths.config.join("projects").join(format!("{id}.json"))
    }

    pub fn revoke(&self, paths: &Paths) -> Res<serde_json::Value> {
        use crate::relay;
        use crate::session::{Channel, Store};
        let store = Store { paths, project: self.clone() };
        let _lock = store.lock_project()?;
        let mut project = Self::load_id(paths, &self.workspace_id)?;
        project.share_acknowledged = false;
        project.save(paths)?;
        for link in relay::all(paths).into_iter().filter(|l| l.workspace_id == self.workspace_id && relay::busy(l)) {
            if let Some(turn) = link.turn {
                relay::cancel(paths, &link.link_id, &turn.id)?;
            }
        }
        let mut cancelled = 0;
        let mut requested = 0;
        for task in
            store.tasks().into_iter().filter(|t| t.channel == Channel::WebMcp && (t.status.active() || t.token_sha256.is_some()))
        {
            let result = store.cancel(Some(&task.task_id), task.oc_session.as_deref())?;
            match result["cancel"].as_str() {
                Some("done") => cancelled += 1,
                Some("requested") => requested += 1,
                _ => {}
            }
        }
        Ok(serde_json::json!({"revoked":true, "cancelled":cancelled, "requested":requested, "remote":"UNKNOWN"}))
    }

    pub fn save(&self, paths: &Paths) -> Res<()> {
        let json = serde_json::to_vec_pretty(self).expect("serializable");
        atomic_write(&Self::file(paths, &self.workspace_id), &json, 0o600)
    }

    pub fn load_id(paths: &Paths, id: &str) -> Res<Self> {
        let file = Self::file(paths, id);
        let bytes = std::fs::read(&file).map_err(io(file.display()))?;
        let project: Self = serde_json::from_slice(&bytes)
            .map_err(|e| crate::util::NtlError { code: "CONFIG", message: format!("{}: {e}", file.display()) })?;
        if project.schema_version != 1 || project.workspace_id != workspace_id(&project.root) {
            return err("CONFIG", format!("{}: sai phiên bản hoặc root không khớp workspace_id", file.display()));
        }
        Ok(project)
    }

    /// The trusted project that contains `dir`. Being inside a Git repository is not enough: `ntl init` grants trust.
    pub fn find(paths: &Paths, dir: &Path) -> Res<Self> {
        let root = repo_root(dir)?;
        let id = workspace_id(&root);
        if !Self::file(paths, &id).exists() {
            return err("NOT_TRUSTED", format!("{} chưa được tin cậy. Chạy: ntl init --test 'id=lệnh'", root.display()));
        }
        Self::load_id(paths, &id)
    }

    /// Whether the user has already authorized an MCP patch touching exactly these paths.
    pub fn auto_approves<'a>(&self, mut paths: impl Iterator<Item = &'a str>) -> bool {
        self.write_policy == WritePolicy::Auto
            && (self.auto_paths.is_empty() || paths.all(|p| self.auto_paths.iter().any(|a| within(p, a))))
    }

    pub fn test(&self, id: &str) -> Res<&TestSpec> {
        self.tests
            .iter()
            .find(|t| t.id == id)
            .map_or_else(|| err("POLICY", format!("test_id không có trong allowlist: {id}")), Ok)
    }
}

/// `path` is `dir` itself or lies below it.
pub fn within(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

pub fn workspace_id(root: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    sha256(root.as_os_str().as_bytes())[..16].to_string()
}

pub fn repo_root(dir: &Path) -> Res<PathBuf> {
    let Ok(top) = git_text(dir, &["rev-parse", "--show-toplevel"]) else {
        return err(
            "NO_GIT",
            format!("{} không nằm trong Git repo. Tạo bản thử: git init && git add -A && git commit -m base", dir.display()),
        );
    };
    std::fs::canonicalize(&top).map_err(io(top))
}

/// `id=argv` where argv is whitespace separated, or a JSON array when arguments contain spaces.
/// There is no shell: the first element is executed directly.
pub fn parse_test(spec: &str) -> Res<TestSpec> {
    let Some((id, command)) = spec.split_once('=') else {
        return err("CONFIG", "--test cần dạng id=lệnh");
    };
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) {
        return err("CONFIG", format!("test_id chỉ gồm chữ, số, - và _: {id}"));
    }
    let argv: Vec<String> = if command.trim_start().starts_with('[') {
        match serde_json::from_str(command) {
            Ok(v) => v,
            Err(e) => return err("CONFIG", format!("argv JSON: {e}")),
        }
    } else {
        command.split_whitespace().map(str::to_string).collect()
    };
    if argv.is_empty() {
        return err("CONFIG", "argv rỗng");
    }
    Ok(TestSpec { id: id.to_string(), argv, timeout_s: 120, ro_binds: vec![], warm: None })
}
