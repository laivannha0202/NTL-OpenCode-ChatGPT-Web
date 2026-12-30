//! Auto and Think as the user knows them on chatgpt.com. ntl has no way to set or read the site's mode, so this module
//! only keeps what the user chose and what the user saw, and says plainly what `/models` offers and why.
use crate::config::{Paths, Project, WebMode};
use crate::evidence;
use crate::relay;
use crate::util::{Res, atomic_write, err, now};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;

/// The site changes what an account may use, so an old observation counts as no observation.
const OBSERVATION_TTL: u64 = 24 * 3600;
const MAX_SESSIONS: usize = 200;

/// The day the sources were read by hand; see docs/v5-transport.md.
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
    let proofs = [WebMode::Auto, WebMode::Think].map(|m| relay::proof(paths, m));
    let answered = proofs.iter().filter_map(|p| p.answered_at).max();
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
        {"id": "opencode_to_chatgpt", "state": if answered.is_some() { "REAL_TURN" } else { "UNVERIFIED" }, "checked_at": answered,
         "why": if answered.is_some() { Value::Null } else { json!("chưa có lượt nào từ OpenCode đi qua thẻ NTL tới ChatGPT thật và trả lời về") },
         "next": "nối tunnel theo docs/tunnel.vi.md, rồi: ntl open --web --trial auto"},
        {"id": "chatgpt_to_ntl", "state": state, "checked_at": run["verified_at"], "why": run["reason"], "next": next},
        {"id": "reply_in_opencode", "state": if answered.is_some() { "REAL_TURN" } else { "MANUAL" }, "checked_at": answered,
         "why": "trong ntl open --web, ChatGPT nộp câu trả lời bằng tool submit_reply. Ngoài ra câu trả lời về qua clipboard",
         "next": "ntl open --web, hoặc /ntl-apply sau khi bấm Copy"},
    ])
}

pub fn report(paths: &Paths, session: Option<&str>, project: Option<&Project>) -> Value {
    let all = load(paths);
    let chosen = session.and_then(|s| all.selected.get(s)).map(|(mode, _)| *mode);
    let modes: Vec<Value> = WebMode::value_variants()
        .iter()
        .map(|&mode| {
            let observed = seen(&all, mode);
            let proof = relay::proof(paths, mode);
            let (missing, next) = match (proof.answered_at, proof.seen) {
                (None, _) => ("chưa có lượt thật nào đi và về", format!("ntl open --web --trial {}", mode.name())),
                (Some(_), None) => ("bạn chưa xác nhận chế độ đã thấy", format!("ntl modes --trial {0} --saw auto|think", mode.name())),
                (Some(_), Some(saw)) if saw != mode => ("lượt thử đã chạy ở chế độ khác", format!("ntl open --web --trial {}", mode.name())),
                _ => ("", "ntl open --web".into()),
            };
            json!({
                "mode": mode, "selected": chosen == Some(mode), "in_models": relay::verified(paths, mode),
                "real_answer_at": proof.answered_at, "mode_seen": proof.seen, "mode_seen_at": proof.seen_at,
                "mode_seen_by": if proof.seen.is_some() { "user_observed" } else { "none" },
                "real_task_done_at": proof.task_done_at, "missing": missing, "next": next,
                "manual": match observed { Some((false, _)) => "MODE_UNAVAILABLE", _ => "AVAILABLE" },
                "account_access": match observed { Some((true, _)) => "available", Some((false, _)) => "unavailable", None => "unknown" },
                "account_access_by": if observed.is_some() { "user_observed" } else { "none" },
                "account_access_at": observed.map(|(_, at)| at), "backend_confirmed": "unknown", "streaming": false,
            })
        })
        .collect();
    json!({
        "modes": modes, "dimensions": dimensions(paths, project),
        "relay": session.map(|s| relay::describe(paths, s)),
        "reason": "/models chỉ có một chế độ sau khi một lượt thật từ OpenCode đi và về, và bạn xác nhận chế độ đã thấy. ntl không chọn \
                   hay đọc được chế độ trên chatgpt.com, nên bạn tự chọn trong đoạn chat",
        "checked": CHECKED, "sources": SOURCES,
    })
}
