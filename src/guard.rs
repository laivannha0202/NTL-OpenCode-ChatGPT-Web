//! `ntl open`: starts OpenCode so that no model provider can be reached, or refuses to start it.
//!
//! Strict mode has two independent layers. OpenCode gets a private profile whose policies deny every provider, and
//! its whole process tree runs in a network namespace with nothing but loopback. The second layer does not depend on
//! how OpenCode reads its settings. `--chatgpt` needs the network, so it only has the first layer and says so.
use crate::capability::find_program;
use crate::config::Paths;
use crate::install;
use crate::util::{Res, atomic_write, err, io, now, private_dir};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Everything else in the user's environment is dropped: provider keys, OPENCODE_* overrides, proxies.
const KEEP_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TERM",
    "COLORTERM",
    "TERM_PROGRAM",
    "TMUX",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "DBUS_SESSION_BUS_ADDRESS",
    "TMPDIR",
    "EDITOR",
    "VISUAL",
];
/// Only for `--chatgpt`, which has to reach OpenAI.
const KEEP_NETWORK_ENV: &[&str] =
    &["HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS"];

const UNVERIFIED: &str = "COST_GUARD_UNVERIFIED";

struct Guard<'a> {
    paths: &'a Paths,
    opencode: PathBuf,
    dir: &'a Path,
    chatgpt: bool,
}

impl Guard<'_> {
    /// Strict and ChatGPT sign-in never share a credential store.
    fn profile(&self) -> PathBuf {
        self.paths.state.join("opencode").join(if self.chatgpt { "chatgpt" } else { "free" })
    }

    fn prepare(&self) -> Res<()> {
        for name in ["config", "data", "state", "cache"] {
            private_dir(&self.profile().join(name))?;
        }
        install::write_plugin(&self.profile().join("config/opencode/plugins/ntl-web"))
    }

    fn config(&self) -> String {
        let mut policies = vec![];
        for action in
            ["provider.use", "integration.use", "integration.connect", "websearch.use", "mcp.use", "experimental.server.pair"]
        {
            policies.push(json!({"action": action, "resource": "*", "effect": "deny"}));
        }
        if self.chatgpt {
            policies.push(json!({"action": "provider.use", "resource": "openai", "effect": "allow"}));
            policies.push(json!({"action": "integration.connect", "resource": "openai", "effect": "allow"}));
            for resource in ["openai", "openai#*"] {
                policies.push(json!({"action": "integration.use", "resource": resource, "effect": "allow"}));
            }
        }
        json!({"policies": policies, "share": "disabled", "update": "disable"}).to_string()
    }

    /// `program` with the locked environment, inside the network namespace unless `--chatgpt`.
    fn command(&self, program: &Path) -> Command {
        let mut c = if self.chatgpt {
            Command::new(program)
        } else {
            let mut c = Command::new("/usr/bin/bwrap");
            c.args(["--dev-bind", "/", "/", "--unshare-net", "--die-with-parent", "--"]).arg(program);
            c
        };
        c.current_dir(self.dir).env_clear();
        let kept = std::env::vars_os().filter(|(k, _)| {
            k.to_str()
                .is_some_and(|k| KEEP_ENV.contains(&k) || k.starts_with("LC_") || (self.chatgpt && KEEP_NETWORK_ENV.contains(&k)))
        });
        c.envs(kept);
        for (var, name) in
            [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache")]
        {
            c.env(var, self.profile().join(name));
        }
        // The plugin starts `ntl rpc` from inside this profile; it still has to find the user's own ntl state.
        c.envs(self.paths.inherited());
        c.env("OPENCODE_CONFIG_CONTENT", self.config())
            .env("OPENCODE_CONFIG_PROJECT_DISABLE", "1")
            .env("OPENCODE_DISABLE_CLAUDE_CODE", "1")
            .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
            .env("OPENCODE_DISABLE_FREE_MODELS", "1");
        if !self.chatgpt {
            c.env("OPENCODE_DISABLE_MODELS_FETCH", "1");
        }
        c
    }

    fn ask(&self, args: &[&str]) -> Res<String> {
        let out = self.command(&self.opencode).args(args).arg("--standalone").stdin(Stdio::null()).output();
        match out {
            Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
            _ => err(UNVERIFIED, format!("opencode {} không chạy được trong profile riêng, ntl không mở", args.join(" "))),
        }
    }

    /// Ask the locked OpenCode itself what it could reach. Nothing the user typed has been handed over yet.
    fn verify(&self) -> Res<Value> {
        if !self.chatgpt {
            let probe = r#"test "$(grep -c : /proc/net/dev)" = 1"#;
            let isolated = self.command(Path::new("/bin/sh")).args(["-c", probe]).stdin(Stdio::null()).output();
            if !isolated.is_ok_and(|o| o.status.success()) {
                return err(UNVERIFIED, "không tạo được không gian mạng riêng bằng bubblewrap, ntl không mở OpenCode");
            }
        }
        let listed = self.ask(&["models"])?;
        let models: Vec<&str> = listed.lines().map(str::trim).filter(|l| l.contains('/')).collect();
        if let Some(model) = models.iter().find(|m| !(self.chatgpt && m.starts_with("openai/"))) {
            return err(UNVERIFIED, format!("OpenCode vẫn cho phép {model} dù đã khóa. Kiểm tra /etc/opencode"));
        }
        let mut providers: Vec<&str> = models.iter().filter_map(|m| m.split('/').next()).collect();
        providers.dedup();
        let mut auth = "none";
        if self.chatgpt {
            // Prints connection types and labels, never the secret.
            let text = self.ask(&["auth", "list", "--format", "json"])?;
            let list: Value = serde_json::from_str(&text)
                .map_err(|_| crate::util::NtlError {
                    code: UNVERIFIED, message: "không đọc được loại đăng nhập".into()
                })?;
            for connection in
                list.as_array().into_iter().flatten().flat_map(|i| i["connections"].as_array().into_iter().flatten())
            {
                if connection["type"] != "credential" || connection["method"] != "oauth" {
                    return err(
                        UNVERIFIED,
                        "profile ChatGPT đang có API key, loại này tính tiền theo lượt gọi. Gỡ bằng: ntl open --chatgpt -- auth logout",
                    );
                }
                auth = "chatgpt_oauth";
            }
        }
        Ok(json!({
            "observed_at": now(), "mode": if self.chatgpt { "chatgpt_plan" } else { "strict_free" },
            "provider_ids": providers, "auth_kind": auth, "fallback_attempts": if self.chatgpt { json!("UNKNOWN") } else { json!(0) },
            "paid_inference_requests_observed": if self.chatgpt { json!("UNKNOWN") } else { json!(0) },
            "coverage": if self.chatgpt {
                "chỉ kiểm tra danh sách provider và loại đăng nhập trước khi mở. Không quan sát mạng"
            } else {
                "mọi tiến trình con của lần ntl open này: nhân Linux chỉ cho loopback, nên không gọi ra ngoài được. \
                 Không gồm opencode mở ngoài ntl, trình duyệt và tunnel-client"
            },
            "charge_evidence": "UNKNOWN",
        }))
    }
}

/// `--server` would attach to someone else's OpenCode, with its own providers. Other subcommands manage shared services.
fn check_args(dir: &Path, chatgpt: bool, args: &[String]) -> Res<()> {
    if let Some(bad) = args.iter().find(|a| *a == "--server" || a.starts_with("--server=")) {
        return err(UNVERIFIED, format!("{bad} nối tới OpenCode khác, nằm ngoài phạm vi ntl kiểm soát"));
    }
    let Some(first) = args.first().filter(|a| !a.starts_with('-')) else { return Ok(()) };
    let known = ["run", "mini", "models", "session", "stats"].contains(&first.as_str()) || (chatgpt && first == "auth");
    if known || dir.join(first).is_dir() {
        return Ok(());
    }
    err(UNVERIFIED, format!("ntl open không chuyển lệnh \"{first}\" cho OpenCode"))
}

fn report_path(paths: &Paths) -> PathBuf {
    paths.state.join("cost-guard.json")
}

/// What the last `ntl open` established. Absent evidence is UNKNOWN, never zero.
pub fn last_report(paths: &Paths) -> Value {
    fs::read(report_path(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| {
        json!({"observed_at": null, "mode": "none", "provider_ids": [], "auth_kind": "UNKNOWN", "fallback_attempts": "UNKNOWN",
            "paid_inference_requests_observed": "UNKNOWN", "coverage": "chưa mở OpenCode bằng ntl open lần nào",
            "charge_evidence": "UNKNOWN"})
    })
}

pub fn open(paths: &Paths, dir: &Path, chatgpt: bool, args: &[String]) -> Res<Value> {
    check_args(dir, chatgpt, args)?;
    let Some(opencode) = find_program(paths, "opencode") else {
        return err("BLOCKED", "không tìm thấy opencode");
    };
    let guard = Guard { paths, opencode, dir, chatgpt };
    guard.prepare()?;
    let report = guard.verify()?;
    atomic_write(&report_path(paths), &serde_json::to_vec_pretty(&report).expect("serializable"), 0o600)?;
    if chatgpt {
        eprintln!(
            "Lưu ý [AUTH_PLAN_UNSUPPORTED với Free]: OpenCode ghi luồng này cần Plus/Pro, người dùng Free báo lỗi 400.\n\
             Đây là Responses API dùng hạn mức gói, không phải phiên ChatGPT Web. Phí: UNKNOWN."
        );
    }
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let e = guard.command(&guard.opencode).args(args).arg("--standalone").exec();
    Err(io("opencode")(e))
}
