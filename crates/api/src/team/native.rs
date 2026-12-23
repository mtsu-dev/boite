//! The agents that an agent starts by its own means. Boite tells of them, and can do nothing with them.

use crate::{Time, none};
use serde::{Deserialize, Serialize};

/// What a call says of one of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeUpdate {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    /// What it was asked.
    #[serde(default, skip_serializing_if = "none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    pub status: NativeStatus,
    #[serde(default, skip_serializing_if = "none")]
    pub result: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeStatus {
    Running,
    Done,
    Error,
    Stopped,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeAgent {
    #[serde(flatten)]
    pub about: NativeUpdate,
    /// The call that started it.
    pub tool_id: String,
    pub started_at: Time,
    /// Only on one that is a program of its own, which ends when that does.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<NativeSource>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub finished_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeSource {
    Process,
}
