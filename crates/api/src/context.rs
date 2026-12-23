//! What a conversation starts with besides its own prompt, when that is not everything the agent has.

use crate::none;
use serde::{Deserialize, Serialize};

/// Chosen when the conversation begins, and never after that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextMode {
    /// The preset this is, or `custom`.
    pub label: String,
    /// The instruction files of the person and of the project.
    pub instructions: bool,
    /// What Boite tells every agent.
    pub guides: bool,
    pub mcp: bool,
    pub hooks: bool,
    /// The tools of the agent that it keeps, by its own names. All of them without a list.
    pub tools: Option<Vec<String>>,
    /// What it is told ahead of everything else.
    pub rules: Option<String>,
    /// What the agent left out only a part of, though it reads as left out: `tools` for all but those it cannot be
    /// without.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partly: Vec<String>,
}

/// A context as somebody asks for it: the name of a preset, or that and what is different.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Asked {
    Preset(String),
    Parts(Box<Parts>),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Parts {
    #[serde(default, skip_serializing_if = "none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drop: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub rules: Option<String>,
}
