//! The conversations a mochi has on its desk.

use crate::{MochiId, QuestionId, ThreadId, Time, none};
use serde::{Deserialize, Serialize};

/// A conversation on its desk.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub agent_id: MochiId,
    pub thread_id: ThreadId,
    pub title: String,
    /// `<core>/<project>` for one of another machine.
    pub project_id: Option<String>,
    pub origin: Origin,
    pub since: Time,
    /// Only of one of this machine.
    #[serde(default, skip_serializing_if = "none")]
    pub created_at: Option<Time>,
    pub state: WatchState,
    pub stalled_since: Option<Time>,
    pub last_activity_at: Time,
    pub pull_request: Option<WatchedPull>,
    pub question: Option<WatchedQuestion>,
    /// The machine it is on, when that is another one, and why that one does not answer.
    #[serde(default, skip_serializing_if = "none")]
    pub core_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub unreachable: Option<String>,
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
