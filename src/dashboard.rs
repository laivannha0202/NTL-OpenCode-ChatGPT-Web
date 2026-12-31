//! Trang quản trị cục bộ.
use crate::config::{Paths, Project};
use crate::util::{Res, err};
use serde_json::Value;

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Trạng thái
    List,
}

pub fn run(_paths: &Paths, _project: Res<Project>, _command: Cmd) -> Res<Value> {
    err("STATE", "chưa có")
}
