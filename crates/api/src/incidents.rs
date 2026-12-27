//! What went wrong in a project: a crash, a broken tool, a guard an agent had to work around. Only for this machine,
//! its devices and the agents of that project, and only once the owner turned it on. The agent of another project can
//! leave a report there, or say what fixes one, and reads nothing.

use crate::{
    AGENT,
    Audience::Members,
    DEVICE, ProjectId, ThreadId, Time,
    call::{events, methods},
    none,
    rules::given,
    text::words,
};
use serde::{Deserialize, Serialize};
use std::fmt;

methods! {
    /// The open ones first and the most urgent of them, then the others from the last that was resolved.
    List = "incidents.list" (ListParams) -> Listed, DEVICE | AGENT;
    /// Reports one, or adds to the one that already says so.
    Create = "incidents.create" (CreateParams) -> Created, DEVICE | AGENT;
    Update = "incidents.update" (UpdateParams) -> Incident, DEVICE | AGENT;
    /// Says which pull request fixes one, and its merge into the default branch closes it.
    Fix = "incidents.fix" (FixParams) -> Fixing, AGENT;
}

events! {
    Changed = "incidents.changed", |told| Members(told.project_id), DEVICE | AGENT;
}

/// Characters of each text, tags of one incident, changes it remembers, open ones an agent may leave, and how many an
/// answer has.
pub const LONGEST_TITLE: usize = 200;
pub const LONGEST_BODY: usize = 20_000;
pub const LONGEST_NOTE: usize = 4000;
pub const SHORTEST_RESOLUTION: usize = 10;
pub const TAGS: usize = 12;
pub const HISTORY: usize = 200;
pub const LEFT_OPEN: usize = 500;
pub const LISTED: usize = 500;

words! {
    #[derive(Default)]
    IncidentStatus {
        #[default]
        Open = "open",
        InProgress = "in_progress",
        Resolved = "resolved",
    }
}

impl fmt::Display for IncidentStatus {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(self.word())
    }
}

/// The most urgent first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Priority {
    P0,
    P1,
    #[default]
    P2,
    P3,
}

/// Who did something. The core says it, never whoever asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub kind: ActorKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    /// The agent and its model at that moment: `claude/opus`.
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub device_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActorKind {
    Owner,
    Device,
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Created,
    ReportedAgain,
    Edited,
    Priority,
    Tags,
    Assigned,
    Unassigned,
    Status,
    Resolved,
    Reopened,
    Note,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub at: Time,
    pub actor: Actor,
    pub action: Action,
    #[serde(default, skip_serializing_if = "none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub note: Option<String>,
}

/// What was done or found.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Resolution {
    pub text: String,
    pub by: Actor,
    pub at: Time,
}

/// The pull request that fixes it, and who said so.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fixer {
    pub url: String,
    pub by: Actor,
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Incident {
    /// Its number in the project, which a message names as `!12`. None is ever given twice.
    pub id: u32,
    pub project_id: ProjectId,
    /// The conversation it was reported from.
    pub thread_id: Option<ThreadId>,
    pub title: String,
    pub body: String,
    pub status: IncidentStatus,
    pub priority: Priority,
    pub tags: Vec<String>,
    pub machine: String,
    pub reporter: Actor,
    /// The conversations whose agents ever resolved it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolver_thread_ids: Vec<ThreadId>,
    pub assignee: Option<Actor>,
    pub resolution: Option<Resolution>,
    /// What it waits for to be closed.
    #[serde(default, skip_serializing_if = "none")]
    pub fix: Option<Fixer>,
    /// How many times it was reported.
    pub reports: u32,
    /// What makes two reports the same one, when it is not the title.
    #[serde(default, skip_serializing_if = "none")]
    pub fingerprint: Option<String>,
    pub created_at: Time,
    pub updated_at: Time,
    pub resolved_at: Option<Time>,
    /// The oldest first.
    pub history: Vec<Entry>,
}

/// The project a call is about: that of a conversation, or the one it names. An agent names another than its own only
/// to report there and to say what fixes an incident of it.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub project_id: Option<ProjectId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    #[serde(flatten)]
    pub scope: Scope,
    /// Only what the agent of the conversation reported or resolved.
    #[serde(default, skip_serializing_if = "none")]
    pub participated: Option<bool>,
    /// The numbers below this one, from the last. Zero: from the last of all.
    #[serde(default, skip_serializing_if = "none")]
    pub before_id: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<Vec<IncidentStatus>>,
    #[serde(default, skip_serializing_if = "none")]
    pub priority: Option<Vec<Priority>>,
    /// Those that have all of these.
    #[serde(default, skip_serializing_if = "none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub ids: Option<Vec<u32>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub incidents: Vec<Incident>,
    /// Where the next page begins.
    #[serde(default, skip_serializing_if = "none")]
    pub next_before_id: Option<u32>,
    /// Of the whole project.
    pub counts: Counts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub open: usize,
    pub in_progress: usize,
    pub resolved: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CreateParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub title: String,
    #[serde(default, skip_serializing_if = "none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub fingerprint: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Created {
    /// For the agent of another project: its number, and beside it only what that agent said.
    pub incident: Incident,
    /// An open one said the same, and took the report.
    pub duplicate: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub incident_id: u32,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<IncidentStatus>,
    #[serde(default, skip_serializing_if = "none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "none")]
    pub tags: Option<Vec<String>>,
    /// Whoever asks takes it. Null lets it go.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub assign: Option<Option<Oneself>>,
    /// Goes with `resolved`.
    #[serde(default, skip_serializing_if = "none")]
    pub resolution: Option<String>,
    /// Why it is open again, or anything worth writing down.
    #[serde(default, skip_serializing_if = "none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub incident_id: u32,
    /// The address of the pull request.
    pub url: String,
}

/// What an incident waits for, without a word of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fixing {
    pub incident_id: u32,
    pub url: String,
    /// The default branch, where it has to be merged.
    pub base: String,
    /// It was merged there already, which closed the incident.
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Oneself {
    #[serde(rename = "self")]
    Itself,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub project_id: ProjectId,
    pub incident: Incident,
    pub change: Action,
    /// This made an urgent one need somebody.
    pub critical: bool,
}
