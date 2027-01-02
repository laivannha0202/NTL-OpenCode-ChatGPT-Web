//! The few choices a user may change for a profile. Everything here has a safe default, so a missing or damaged file
//! changes nothing about what ntl may do.
use crate::config::{Paths, WebMode};
use crate::util::{Res, atomic_write, err};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub think_only: bool,
    pub auto_only: bool,
    pub hands_free: bool,
    /// Bring a lost chat window back by itself while a request waits for it.
    pub recover_windows: bool,
    /// Seconds after the last session and outstanding work, or None to retain resources.
    pub resource_idle_s: Option<u32>,
    /// How many requests of this profile may be with ChatGPT at once.
    pub parallel: u32,
    /// Keep local counts of what went wrong and how long things took.
    pub metrics: bool,
    pub metrics_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            think_only: false,
            auto_only: false,
            hands_free: false,
            recover_windows: true,
            resource_idle_s: Some(60),
            parallel: 2,
            metrics: true,
            metrics_days: 30,
        }
    }
}

impl Settings {
    pub fn only_mode(&self) -> Option<WebMode> {
        if self.think_only {
            Some(WebMode::Think)
        } else if self.auto_only {
            Some(WebMode::Auto)
        } else {
            None
        }
    }
}

pub fn load(paths: &Paths) -> Settings {
    fs::read(paths.config.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// `None` shows, `Some((name, value))` changes one.
pub fn run(paths: &Paths, change: Option<(&str, &str)>) -> Res<Value> {
    let mut all = load(paths);
    if let Some((name, value)) = change {
        let switch = || match value {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => err("SCHEMA", format!("{name} nhận on hoặc off")),
        };
        let number = |low: u32, high: u32| match value.parse::<u32>() {
            Ok(n) if (low..=high).contains(&n) => Ok(n),
            _ => err("SCHEMA", format!("{name} nhận số từ {low} đến {high}")),
        };
        match name {
            "think_only" | "auto_only" => {
                let (selected, other) = if name == "auto_only" {
                    (&mut all.auto_only, &mut all.think_only)
                } else {
                    (&mut all.think_only, &mut all.auto_only)
                };
                *selected = switch()?;
                if *selected {
                    *other = false;
                }
            }
            "hands_free" => all.hands_free = switch()?,
            "recover_windows" => all.recover_windows = switch()?,
            "resource_idle_s" => all.resource_idle_s = if value == "off" { None } else { Some(number(1, 3600)?) },
            "metrics" => all.metrics = switch()?,
            "parallel" => all.parallel = number(1, 8)?,
            "metrics_days" => all.metrics_days = number(1, 365)?,
            _ => return err("SCHEMA", format!("không có lựa chọn {name}")),
        }
        atomic_write(&paths.config.join("settings.json"), &serde_json::to_vec_pretty(&all).expect("serializable"), 0o600)?;
    }
    Ok(json!({"profile": paths.profile, "settings": all}))
}
