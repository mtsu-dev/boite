//! What the administrator of a machine decided for everyone on it. Only their file changes it.

use crate::{
    Audience::Everyone,
    DEVICE, Empty, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};

methods! {
    Get = "policy.get" (Empty) -> Policy, DEVICE;
}

events! {
    Changed = "policy.changed", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changed(pub Policy);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    /// The file, or where one would be.
    pub file: Option<String>,
    pub present: bool,
    pub values: Rules,
    /// The names of the rules in force.
    pub locked: Vec<String>,
    pub problems: Vec<Fault>,
    /// The file makes no sense, so every rule is as strict as it can be.
    pub failed_closed: bool,
    pub read_at: Time,
}

impl Policy {
    /// Whether the two say the same, whenever they were read.
    pub fn is_like(&self, other: &Self) -> bool {
        *self == Self { read_at: self.read_at, ..other.clone() }
    }
}

/// A rule that is not there leaves the choice to the person.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    #[serde(default)]
    pub updates: UpdateRules,
    #[serde(default)]
    pub providers: AgentRules,
    #[serde(default)]
    pub previews: PreviewRules,
    /// Whether agents may have the MCP servers of the person.
    #[serde(default, skip_serializing_if = "none")]
    pub mcp: Option<bool>,
    /// Whether an outside agent may reach a mochi.
    #[serde(default, rename = "mochiRemoteAccess", skip_serializing_if = "none")]
    pub mochi_remote_access: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateRules {
    #[serde(default, skip_serializing_if = "none")]
    pub app: Option<UpdateRule>,
    #[serde(default, skip_serializing_if = "none")]
    pub server: Option<UpdateRule>,
    #[serde(default, skip_serializing_if = "none")]
    pub agents: Option<UpdateRule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateRule {
    /// Boite does not even look for them.
    Off,
    /// It shows them, and the person installs them.
    Check,
    /// It installs them.
    Auto,
}

/// The agents that may run here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentRules {
    /// No others.
    #[serde(default, skip_serializing_if = "none")]
    pub allow: Option<Vec<String>>,
    /// Not these, even when they are allowed.
    #[serde(default, skip_serializing_if = "none")]
    pub deny: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRules {
    /// Whether a page of a project may load something from elsewhere.
    #[serde(default, skip_serializing_if = "none")]
    pub remote_resources: Option<bool>,
}

/// One thing wrong with the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fault {
    pub file: String,
    pub field: String,
    pub expected: String,
    pub message: String,
}

/// The rule that keeps an agent from running.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub policy: String,
    pub file: Option<String>,
}
