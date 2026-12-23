//! The conversations a mochi has on its desk.

use crate::{MochiId, ProjectId, QuestionId, ThreadId, Time};
use serde::{Deserialize, Serialize};

/// A conversation on its desk.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub agent_id: MochiId,
    pub thread_id: ThreadId,
    pub title: String,
    pub project_id: Option<ProjectId>,
    pub origin: Origin,
    pub since: Time,
    pub created_at: Time,
    pub state: WatchState,
    pub stalled_since: Option<Time>,
    pub last_activity_at: Time,
    pub pull_request: Option<WatchedPull>,
    pub question: Option<WatchedQuestion>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// It only wrote to it.
    Touched,
    Followed,
    Entrusted,
    Started,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WatchState {
    Working,
    Queued,
    NeedsYou,
    Failed,
    Idle,
    Done,
    Archived,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchedPull {
    pub number: u64,
    pub url: String,
    pub state: PullState,
    pub checks: Option<Checks>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PullState {
    Draft,
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checks {
    Pending,
    Passing,
    Failing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchedQuestion {
    pub id: QuestionId,
    pub text: String,
    pub options: Vec<String>,
}

/// A conversation that a person gave it to bring to its end.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entrusted {
    pub thread_id: ThreadId,
    pub agent_id: MochiId,
    pub objective: String,
    pub at: Time,
}
