//! Số đo cục bộ và tự đánh giá.
use crate::config::{Paths, Project};
use crate::util::{Res, err};
use serde_json::Value;

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Số đo
    List,
}

pub fn run(_paths: &Paths, _project: Res<Project>, _command: Cmd) -> Res<Value> {
    err("STATE", "chưa có")
}
