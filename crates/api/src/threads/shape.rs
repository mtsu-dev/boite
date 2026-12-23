//! What an agent sends before the conversation itself: its own prompt and its tools, for whoever asks what fills a
//! context.

use crate::{ThreadId, Time};
use serde::{Deserialize, Serialize};

/// The end of what Claude Code last sent. Sizes are in characters, and four of them are counted as one token.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentShape {
    pub thread_id: ThreadId,
    pub session_id: Option<String>,
    pub status: ShapeStatus,
    /// Of Claude Code.
    pub version: Option<String>,
    pub at: Option<Time>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// How it thinks, and for how many tokens.
    pub thinking: Option<String>,
    pub betas: Vec<String>,
    pub max_tokens: Option<u64>,
    pub system: Vec<Block>,
    pub tools: Vec<ToolShape>,
    /// How many of each are not listed. The sizes count them.
    pub omitted: Sizes,
    pub chars: Sizes,
    pub estimated_tokens: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShapeStatus {
    Ready,
    /// It has not answered yet.
    NoSession,
    /// Its file is gone.
    NoTranscript,
    /// It is older than 2.1.300, and wrote nothing of it.
    Unrecorded,
}

/// A block of the prompt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub chars: usize,
    pub text: String,
    /// The text is not all of it.
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolShape {
    pub name: String,
    pub description_chars: usize,
    /// Of all that is sent of it.
    pub chars: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sizes {
    pub system: usize,
    pub tools: usize,
}
