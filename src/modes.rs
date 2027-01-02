//! Auto and Think as the user knows them on chatgpt.com. ntl has no way to set or read the site's mode, so this module
//! only keeps what the user chose and what the user saw, and says plainly what `/models` offers and why.
use crate::config::{Paths, Project, WebMode};
use crate::evidence;
use crate::relay;
use crate::util::{Res, atomic_write, err, io, now};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;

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

/// Two sessions may choose at the same moment, so nobody writes from an old copy.
fn change(paths: &Paths, change: impl FnOnce(&mut Modes)) -> Res<()> {
    let path = paths.state.join("locks/modes.lock");
    let lock = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    lock.lock().map_err(io(path.display()))?;
    let mut all = load(paths);
    change(&mut all);
    save(paths, &all)
}

pub fn select(paths: &Paths, session: &str, mode: WebMode) -> Res<()> {
    check(paths, mode)?;
    change(paths, |all| {
        all.selected.insert(session.to_string(), (mode, now()));
        while all.selected.len() > MAX_SESSIONS {
            let oldest = all.selected.iter().min_by_key(|(_, (_, at))| *at).map(|(s, _)| s.clone()).expect("not empty");
            all.selected.remove(&oldest);
        }
    })
}

pub fn observe(paths: &Paths, mode: WebMode, available: bool) -> Res<()> {
    change(paths, |all| {
        all.observed.insert(mode, (available, now()));
    })
}

fn seen(modes: &Modes, mode: WebMode) -> Option<(bool, u64)> {
    modes.observed.get(&mode).copied().filter(|(_, at)| now() < at + OBSERVATION_TTL)
}

/// Refuses a mode the user reported missing. Never picks another one for them.
pub fn check(paths: &Paths, mode: WebMode) -> Res<()> {
    if let Some(only) = crate::settings::load(paths).only_mode()
        && mode != only
    {
        return err("POLICY", format!("Hồ sơ chỉ dùng {}. Không chọn {}.", only.name(), mode.name()));
    }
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
fn dimensions(paths: &Paths, project: Option<&Project>, only: Option<WebMode>) -> Value {
    let answered = WebMode::ALL
        .into_iter()
        .filter(|mode| only.is_none_or(|allowed| *mode == allowed))
        .filter_map(|mode| relay::proof(paths, mode).last.map(|r| r.answered_at))
        .max();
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
         "next": if only == Some(WebMode::Think) { "WAITING_FOR_THINK: host chưa xác nhận Think theo tin. Không gửi." }
                 else { "nối tunnel theo docs/tunnel.vi.md, rồi: ntl open --web --trial auto" }},
        {"id": "chatgpt_to_ntl", "state": state, "checked_at": run["verified_at"], "why": run["reason"], "next": next},
        {"id": "reply_in_opencode", "state": if answered.is_some() { "REAL_TURN" } else { "MANUAL" }, "checked_at": answered,
         "why": "trong ntl open --web, ChatGPT nộp câu trả lời bằng tool submit_reply. Ngoài ra câu trả lời về qua clipboard",
         "next": "ntl open --web, hoặc /ntl-apply sau khi bấm Copy"},
    ])
}

pub fn report(paths: &Paths, session: Option<&str>, project: Option<&Project>) -> Value {
    let all = load(paths);
    let only = crate::settings::load(paths).only_mode();
    let chosen = session.and_then(|s| all.selected.get(s)).map(|(mode, _)| *mode);
    let modes: Vec<Value> = WebMode::value_variants()
        .iter()
        .filter(|&&mode| only.is_none_or(|allowed| mode == allowed))
        .map(|&mode| {
            let observed = seen(&all, mode);
            let proof = relay::proof(paths, mode);
            let missing = relay::missing(paths, mode);
            let next = match missing {
                _ if only == Some(WebMode::Think) => "WAITING_FOR_THINK: host chưa xác nhận Think theo tin. Không gửi.".into(),
                _ if only == Some(WebMode::Auto) => "ntl-oc".into(),
                None => "ntl open --web".into(),
                Some(_) if proof.last.is_some() && proof.confirmed.is_none() => {
                    format!("ntl modes --trial {} --saw auto|think", mode.name())
                }
                Some(_) => format!("ntl open --web --trial {}", mode.name()),
            };
            let seen = proof.confirmed.as_ref();
            json!({
                "mode": mode, "selected": only.or(chosen) == Some(mode), "in_models": only.is_some() || missing.is_none(),
                "real_answer_at": proof.last.as_ref().map(|r| r.answered_at),
                "mode_seen": seen.map(|c| c.seen), "mode_seen_at": seen.map(|c| c.at),
                "mode_evidence": if missing.is_none() { "MODE_USER_CONFIRMED" } else { "MODE_UNVERIFIED" },
                "mode_expires_at": seen.map(|c| c.at.saturating_add(relay::CONFIRMED_TTL_S)),
                "dispatch": if mode == WebMode::Think { "WAITING_FOR_THINK" } else { "AUTO_DEFAULT_REQUESTED" },
                "mode_seen_by": if seen.is_some() { "user_observed" } else { "none" },
                "real_task_done_at": proof.task_done_at, "missing": missing, "next": next,
                "manual": match observed { Some((false, _)) => "MODE_UNAVAILABLE", _ => "AVAILABLE" },
                "account_access": match observed { Some((true, _)) => "available", Some((false, _)) => "unavailable", None => "unknown" },
                "account_access_by": if observed.is_some() { "user_observed" } else { "none" },
                "account_access_at": observed.map(|(_, at)| at), "backend_confirmed": "unknown", "streaming": false,
            })
        })
        .collect();
    json!({
        "workspace_id": project.map(|p| &p.workspace_id), "modes": modes, "dimensions": dimensions(paths, project, only),
        "relay": relay::describe(paths, session),
        "reason": if only == Some(WebMode::Auto) { "Auto dùng mặc định của ChatGPT Web. Không xác nhận danh tính mô hình phía máy chủ." }
                  else { "Chọn Think trong /models không bật Think trên ChatGPT. Xác nhận cũ trong 7 ngày không chứng minh chế độ của tin mới." },
        "checked": CHECKED, "sources": SOURCES,
    })
}
