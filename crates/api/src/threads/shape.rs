use crate::{ThreadId, Time};
use serde::{Deserialize, Serialize};

/// What the last request of an agent began with: its instructions and its tools. Lengths are in characters.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentShape {
    pub thread_id: ThreadId,
    pub session_id: Option<String>,
    #[serde(flatten)]
    pub shape: Shape,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shape {
    pub status: ShapeStatus,
    /// Of the agent that wrote it.
    pub version: Option<String>,
    pub at: Option<Time>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// How it thinks, with the tokens it may use for that when they are set.
    pub thinking: Option<String>,
    pub betas: Vec<String>,
    pub max_tokens: Option<u64>,
    pub system: Vec<Block>,
    /// The largest first.
    pub tools: Vec<ToolShape>,
    /// How many are counted below without being in the lists.
    pub omitted: Sizes,
    pub chars: Sizes,
    pub estimated_tokens: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShapeStatus {
    Ready,
    NoSession,
    #[default]
    NoTranscript,
    /// By an agent that did not note its requests yet.
    Unrecorded,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    pub chars: usize,
    pub text: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolShape {
    pub name: String,
    pub description_chars: usize,
    pub chars: usize,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Sizes {
    pub system: usize,
    pub tools: usize,
}
