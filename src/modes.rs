//! Auto and Think as the user knows them on chatgpt.com. ntl has no way to set or read the site's mode, so this module
//! only keeps what the user chose and what the user saw, and says plainly that nothing is offered in `/models`.
use crate::config::{Paths, Project, WebMode};
use crate::evidence;
use crate::util::{Res, atomic_write, err, now};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;

/// The site changes what an account may use, so an old observation counts as no observation.
const OBSERVATION_TTL: u64 = 24 * 3600;
const MAX_SESSIONS: usize = 200;

/// The day the sources were read by hand; see docs/v4-transport.md.
const CHECKED: &str = "2026-12-30";
const SOURCES: &[&str] = &[
    "https://developers.openai.com/siwc/token-sharing-open-source",
    "https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites",
    "https://developers.openai.com/api/docs/guides/secure-mcp-tunnels",
    "https://developers.openai.com/plugins/build/chatgpt-ui",
    "https://developers.openai.com/plugins/build/mcp-events",
    "https://openai.com/policies/terms-of-use/",
];

#[derive(Default, Serialize, Deserialize)]
struct Modes {
    /// OpenCode session -> choice and when it was made.
    #[serde(default)]
    selected: BTreeMap<String, (WebMode, u64)>,
    /// What the user reported seeing on chatgpt.com.
    #[serde(default)]
    observed: BTreeMap<WebMode, (bool, u64)>,
}

fn load(paths: &Paths) -> Modes {
    fs::read(paths.state.join("modes.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(paths: &Paths, modes: &Modes) -> Res<()> {
    atomic_write(&paths.state.join("modes.json"), &serde_json::to_vec(modes).expect("serializable"), 0o600)
}

pub fn selected(paths: &Paths, session: &str) -> Option<WebMode> {
    load(paths).selected.get(session).map(|(mode, _)| *mode)
}

pub fn select(paths: &Paths, session: &str, mode: WebMode) -> Res<()> {
    check(paths, mode)?;
    let mut all = load(paths);
    all.selected.insert(session.to_string(), (mode, now()));
    while all.selected.len() > MAX_SESSIONS {
        let oldest = all.selected.iter().min_by_key(|(_, (_, at))| *at).map(|(s, _)| s.clone()).expect("not empty");
        all.selected.remove(&oldest);
    }
    save(paths, &all)
}

pub fn observe(paths: &Paths, mode: WebMode, available: bool) -> Res<()> {
    let mut all = load(paths);
    all.observed.insert(mode, (available, now()));
    save(paths, &all)
}

fn seen(modes: &Modes, mode: WebMode) -> Option<(bool, u64)> {
    modes.observed.get(&mode).copied().filter(|(_, at)| now() < at + OBSERVATION_TTL)
}

/// Refuses a mode the user reported missing. Never picks another one for them.
pub fn check(paths: &Paths, mode: WebMode) -> Res<()> {
    if seen(&load(paths), mode).is_some_and(|(available, _)| !available) {
        let name = if mode == WebMode::Think { "think" } else { "auto" };
        return err(
            "MODE_UNAVAILABLE",
            format!(
                "bạn đã báo tài khoản không có {name}. ntl không tự đổi. Hãy chọn chế độ khác, hoặc: ntl modes --available {name}"
            ),
        );
    }
    Ok(())
}

/// The three things "GPT Web Free" in `/models` would need, each with its own state. One never stands in for another.
fn dimensions(paths: &Paths, project: Option<&Project>) -> Value {
    let run = project.and_then(|p| evidence::select(paths, &p.workspace_id, None).ok().flatten()).unwrap_or_default();
    let state = match (run["state"].as_str(), run["origin"].as_str()) {
        (Some("ATTESTED" | "COMPLETE"), Some("mock")) => "MOCK",
        (Some("ATTESTED"), _) => "USER_OBSERVED",
        (Some("COMPLETE"), _) => "LOCAL_CHAIN",
        (Some("IN_PROGRESS"), _) => "IN_PROGRESS",
        _ => "UNKNOWN",
    };
    let next = run["next"].as_str().unwrap_or("chatgpt.com/plugins, bấm +: có Add custom MCP server thì chạy ntl probe start");
    json!([
        {"id": "opencode_to_chatgpt", "state": "UNAVAILABLE", "checked_at": CHECKED,
         "why": "chưa kiểm chứng được giao diện chính thức nào để OpenCode mở một lượt trên chatgpt.com và chọn Auto hay Think",
         "next": "docs/v4-transport.md nêu hai hướng cần thử trên tài khoản của bạn"},
        {"id": "chatgpt_to_ntl", "state": state, "checked_at": run["verified_at"], "why": run["reason"], "next": next},
        {"id": "reply_in_opencode", "state": "MANUAL", "checked_at": null,
         "why": "câu trả lời về OpenCode qua clipboard. Với MCP, OpenCode chỉ thấy nhật ký và kết quả test của Rust",
         "next": "/ntl-apply sau khi bấm Copy"},
    ])
}

pub fn report(paths: &Paths, session: Option<&str>, project: Option<&Project>) -> Value {
    let all = load(paths);
    let chosen = session.and_then(|s| all.selected.get(s)).map(|(mode, _)| *mode);
    let modes: Vec<Value> = WebMode::value_variants()
        .iter()
        .map(|&mode| {
            let observed = seen(&all, mode);
            json!({
                "mode": mode, "selected": chosen == Some(mode), "in_models": false,
                "opencode_initiated": "OPENCODE_INITIATED_UNAVAILABLE",
                "manual": match observed { Some((false, _)) => "MODE_UNAVAILABLE", _ => "AVAILABLE" },
                "account_access": match observed { Some((true, _)) => "available", Some((false, _)) => "unavailable", None => "unknown" },
                "account_access_by": if observed.is_some() { "user_observed" } else { "none" },
                "account_access_at": observed.map(|(_, at)| at), "backend_confirmed": "unknown", "streaming": false,
            })
        })
        .collect();
    json!({
        "modes": modes, "dimensions": dimensions(paths, project),
        "reason": "/models không có GPT Web Free Auto hay Think vì chưa có đường chính thức nào đã kiểm chứng để OpenCode gửi lượt vào \
                   chatgpt.com. Bạn tự chọn chế độ trên chatgpt.com",
        "missing": ["gửi lượt vào phiên web", "chọn hoặc đọc chế độ", "nhận phản hồi, có hay không có stream", "hủy lượt đang chạy"],
        "checked": CHECKED, "sources": SOURCES,
    })
}
