//! Skills: hướng dẫn cho ChatGPT, không bao giờ là quyền.
use crate::config::{Paths, Project};
use crate::util::{Res, err};
use serde_json::Value;

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Danh mục skill
    List,
}

pub fn run(_paths: &Paths, _project: Res<Project>, _command: Cmd) -> Res<Value> {
    err("STATE", "chưa có")
}
