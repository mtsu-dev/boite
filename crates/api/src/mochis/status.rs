//! What a mochi is up to.

use crate::{MochiId, RoutineId, ThreadId, Time, merges::Origins, moves::Leaving, none};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub agent_id: MochiId,
    pub thread_id: Option<ThreadId>,
    pub state: State,
    /// What its turn is doing, in a few words.
    pub activity: Option<String>,
    /// Why it cannot run, in a sentence that says what to do.
    pub problem: Option<String>,
    pub next_wake: Option<NextWake>,
    pub unread: u32,
    pub last: Option<Said>,
    pub today: Today,
    pub memory: Option<Pass>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<Apart>,
    /// It goes to another machine.
    #[serde(default, skip_serializing_if = "none")]
    pub leaving: Option<Leaving>,
    /// It was made of others.
    #[serde(default, skip_serializing_if = "none")]
    pub merged: Option<Origins>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Working,
    Queued,
    Waiting,
    Idle,
    Paused,
    Archived,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextWake {
    pub at: Time,
    pub routine_id: RoutineId,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    pub at: Time,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Today {
    pub turns: u32,
    /// Those that no person began.
    pub wakes: u32,
    pub quiet: u32,
    pub cost_usd: f64,
}

/// Its last look back at what was said.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    pub thread_id: ThreadId,
    pub status: PassStatus,
    pub summary: Option<String>,
    pub at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PassStatus {
    Running,
    Done,
    Unchanged,
    Error,
}

/// A routine that runs in a conversation of its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Apart {
    pub thread_id: ThreadId,
    pub routine_id: RoutineId,
    pub started_at: Time,
}
