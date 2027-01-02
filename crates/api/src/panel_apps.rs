//! The small pages an agent makes for a person, which stay in the panel of the conversation. What one shows of a file
//! or of the internet is a source that only the owner can allow.

use crate::{
    AGENT,
    Audience::About,
    DEVICE, OWNER, PanelAppId, PanelSourceId, ProjectId, ThreadId, Time,
    call::{events, methods},
    none,
    threads::ThreadStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

methods! {
    List = "panelApps.list" (Scope) -> Vec<Summary>, DEVICE | AGENT;
    /// A client that already has this version gets no code.
    Read = "panelApps.read" (ReadParams) -> PanelApp, DEVICE | AGENT;
    Create = "panelApps.create" (CreateParams) -> PanelApp, AGENT;
    Open = "panelApps.open" (Target) -> Summary, DEVICE | AGENT;
    Update = "panelApps.update" (UpdateParams) -> PanelApp, AGENT;
    /// Makes the page of an earlier version a new one.
    Restore = "panelApps.restore" (RestoreParams) -> PanelApp, AGENT;
    Save = "panelApps.save" (SaveParams) -> PanelApp, DEVICE | AGENT;
    /// Has the other conversations of the project show it too.
    Pin = "panelApps.pin" (PinParams) -> Summary, AGENT;
    Ask = "panelApps.request" (AskParams) -> PanelApp, AGENT;
    Allow = "panelApps.allow" (SourceParams) -> PanelApp, OWNER;
    Revoke = "panelApps.revoke" (SourceParams) -> PanelApp, AGENT;
    Remove = "panelApps.remove" (RemoveParams) -> Removed, AGENT;
}

events! {
    Changed = "panelApps.changed", |event| About(event.thread_id), DEVICE;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Open,
    Update,
    Data,
    Remove,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    #[serde(default, skip_serializing_if = "none")]
    pub project_id: Option<ProjectId>,
    pub thread_id: ThreadId,
    pub id: PanelAppId,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: PanelAppId,
    /// None for that of a mochi or of its subagent, whose conversation is in no project.
    #[serde(default, skip_serializing_if = "none")]
    pub project_id: Option<ProjectId>,
    /// The conversation whose agent keeps it.
    pub thread_id: ThreadId,
    pub name: String,
    /// What the agent keeps it for.
    pub mission: String,
    pub pinned: bool,
    pub version: u32,
    pub state_version: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelApp {
    #[serde(flatten)]
    pub summary: Summary,
    pub html: String,
    pub state: Value,
    pub sources: Vec<Source>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SourceSpec {
    /// A file of the project, or of the folder a mochi works in.
    File { path: String },
    /// JSON that anybody can read.
    Https { url: String },
    /// How the conversation that keeps the app is doing.
    Thread,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: PanelSourceId,
    pub spec: SourceSpec,
    pub approved: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

/// What a source of a conversation gives.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Work {
    pub status: ThreadStatus,
    pub archived: bool,
    pub running_since: Option<Time>,
    pub updated_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub thread_id: ThreadId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub thread_id: ThreadId,
    pub id: PanelAppId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    #[serde(flatten)]
    pub at: Target,
    #[serde(default, skip_serializing_if = "none")]
    pub known_version: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateParams {
    pub thread_id: ThreadId,
    pub name: String,
    pub mission: String,
    pub html: String,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "crate::rules::some")]
    pub state: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateParams {
    #[serde(flatten)]
    pub at: Target,
    pub version: u32,
    #[serde(default, skip_serializing_if = "none")]
    pub html: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub mission: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreParams {
    #[serde(flatten)]
    pub at: Target,
    pub version: u32,
    pub restore: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    #[serde(flatten)]
    pub at: Target,
    pub version: u32,
    pub state_version: u32,
    pub state: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PinParams {
    #[serde(flatten)]
    pub at: Target,
    pub pinned: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AskParams {
    #[serde(flatten)]
    pub at: Target,
    pub spec: SourceSpec,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceParams {
    #[serde(flatten)]
    pub at: Target,
    pub source_id: PanelSourceId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoveParams {
    #[serde(flatten)]
    pub at: Target,
    pub version: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Removed {
    pub removed: bool,
}
