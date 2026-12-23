//! The agents that the agent of a conversation starts by itself, without Boite.

use crate::{Time, none};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeStatus {
    Running,
    Done,
    Error,
    Stopped,
    /// Nobody says what became of it.
    Unknown,
}

/// What a call says of one of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Native {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    pub status: NativeStatus,
    #[serde(default, skip_serializing_if = "none")]
    pub result: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeAgent {
    #[serde(flatten)]
    pub told: Native,
    /// The call that started it.
    pub tool_id: String,
    pub started_at: Time,
    /// None for one that the agent itself tells of.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<NativeSource>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub finished_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeSource {
    /// Seen among what the conversation has running: what it is known to have come to is how its process ended.
    Process,
}
