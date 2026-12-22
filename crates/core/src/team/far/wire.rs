//! What two machines say to each other about a child. Any version of Boite may be at the other end, so none of these
//! shapes can change: what is new can only be left out by those that do not know it.

use api::{
    Json, ThreadId, TurnId,
    context::Asked as Context,
    letters::Origin,
    none,
    team::{Need, OwnFolder},
    threads::{PermissionMode, Thread},
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::ops::Not;

/// `delegation.start`: a child to start, or whether one was.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Asked {
    Start(Box<Start>),
    Lookup(Lookup),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lookup {
    pub lookup: bool,
    pub parent_id: ThreadId,
    pub request_id: String,
    pub fingerprint: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    pub parent: Parent,
    pub request_id: String,
    /// What was asked in short: the same request with another one is refused.
    pub fingerprint: String,
    pub task: String,
    pub title: String,
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub workflow: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub mochi: Option<bool>,
    /// The one named like that of the parent without it.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Context>,
    pub route: Route,
    pub permission_mode: PermissionMode,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Parent {
    pub thread_id: ThreadId,
    pub title: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub project: String,
    #[serde(default, skip_serializing_if = "none")]
    pub incognito: Option<bool>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub provider_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    /// It was chosen among the models of the machine it goes to: that one or nothing.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub strict: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub child_id: ThreadId,
    pub at: i64,
    pub state: State,
}

/// A child as its machine last saw it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub thread: Json<Thread>,
    pub last_turn: Option<Turn>,
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs_input: Vec<Need>,
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<OwnFolder>,
    /// The name of its project there.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    /// Its machine also says when it begins or ends to watch something between two turns.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub reports_watch_changes: bool,
}

/// `delegation.report`. Each is read by itself: one that makes no sense does not keep the others from being heard.
#[derive(Serialize, Deserialize)]
pub struct Reports {
    pub reports: Vec<Box<RawValue>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub key: String,
    pub parent_id: ThreadId,
    pub child_id: ThreadId,
    /// That of its start, for a parent that never had the answer.
    pub request_id: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "none")]
    pub state: Option<State>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub removed: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub letter: Option<Said>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub origin: Origin,
    pub request_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub checkpoint: Option<bool>,
}

/// `delegation.stop`.
#[derive(Serialize, Deserialize)]
pub struct Stops {
    pub stops: Vec<Box<RawValue>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stop {
    pub key: String,
    /// They are applied in this order, each once.
    pub seq: i64,
    pub parent_id: ThreadId,
    pub child_id: ThreadId,
    /// Its parent is put away, and it goes too.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub retire: bool,
    /// Whoever stopped it needs not hear that it is.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub silent: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Stopped {
    pub stopped: u32,
    pub applied: Vec<String>,
}

/// `delegation.letter`: what a parent tells its child, or answers it. The stops that did not arrive yet come first.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Words {
    pub parent_id: ThreadId,
    pub child_id: ThreadId,
    pub request_id: String,
    pub text: String,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "none")]
    pub seq: Option<i64>,
    #[serde(flatten)]
    pub last: Before,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_stops: Vec<Before>,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Before {
    #[serde(default, skip_serializing_if = "none")]
    pub stop: Option<i64>,
    #[serde(default, skip_serializing_if = "none")]
    pub silent_stop: Option<bool>,
}

#[derive(Serialize, Deserialize)]
pub struct Receipt {
    pub id: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "none")]
    pub answered: Option<String>,
}

/// `delegation.read`: a page of what a turn of a child answered.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub parent_id: ThreadId,
    pub child_id: ThreadId,
    pub turn_id: TurnId,
    #[serde(default, skip_serializing_if = "none")]
    pub offset: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

/// `delegation.resume`: whether a child that waited for its plan may go on.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoesOn {
    pub parent_id: ThreadId,
    pub child_id: ThreadId,
    /// The last stop it was given.
    pub stop: i64,
}

#[derive(Serialize, Deserialize)]
pub struct Allowed {
    pub allowed: bool,
}

/// `delegation.catalog`: what runs there, seen from a conversation on this.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Of {
    pub provider_id: String,
    pub model: Option<String>,
}

/// `thread.start`: a conversation to start there, for one here.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    pub from: Parent,
    /// The name, the id or the folder of a project there.
    pub project: String,
    pub prompt: String,
    pub title: String,
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Context>,
    pub request_id: String,
    pub agent: Runs,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Runs {
    #[serde(flatten)]
    pub route: Route,
    pub permission_mode: PermissionMode,
}
