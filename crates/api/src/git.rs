//! What git says of the folder a conversation works in.

use crate::{AGENT, DEVICE, ThreadId, call::methods, none, rules::here, threads::ThreadParams};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<GitChange>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitChange {
    /// From the folder of the conversation: one outside of it starts with `../`.
    pub path: String,
    pub status: GitChangeStatus,
    pub old_path: Option<String>,
    pub staged: bool,
    /// `null` where lines do not count: a binary or an untracked file.
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GitChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Untracked,
    Conflict,
}

/// Both sides of one file. A side that does not exist is `null`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: GitChangeStatus,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    pub binary: bool,
    /// One side is longer than what is shown.
    pub truncated: bool,
    /// Said when the file may be run now and could not before, or the other way round.
    #[serde(default, skip_serializing_if = "none")]
    pub executable: Option<bool>,
}

methods! {
    Status = "git.status" (ThreadParams) -> GitStatus, DEVICE | AGENT;
    Diff = "git.diff" (DiffParams) -> GitDiff, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffParams {
    pub thread_id: ThreadId,
    pub path: String,
    /// What the files on disk are compared to: `HEAD` unless it says otherwise.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "here")]
    pub r#ref: Option<Value>,
    /// The origin the status gave the path, `null` for none. Absent, the core asks git.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "here")]
    pub old_path: Option<Value>,
}
