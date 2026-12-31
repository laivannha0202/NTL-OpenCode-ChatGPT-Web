//! Cập nhật cạnh bản đang dùng.
use crate::config::{Paths, Project};
use crate::util::{Res, err};
use serde_json::Value;

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Các bản đã có
    List,
}

pub fn run(_paths: &Paths, _project: Res<Project>, _command: Cmd) -> Res<Value> {
    err("STATE", "chưa có")
}
