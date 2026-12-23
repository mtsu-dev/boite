//! What agents leave running when their turn is over.

use crate::{ThreadId, Time, TurnId};
use serde::{Deserialize, Serialize};

/// Something the agent left running, which outlives its turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTask {
    pub id: String,
    pub kind: BackgroundKind,
    pub description: String,
    /// The call that started it.
    pub tool_id: Option<String>,
    pub started_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundKind {
    Shell,
    Agent,
    Monitor,
    Workflow,
    Other,
}

impl BackgroundKind {
    /// What one is called that has no name.
    pub fn word(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Agent => "agent",
            Self::Monitor => "monitor",
            Self::Workflow => "workflow",
            Self::Other => "other",
        }
    }
}

/// What a row says of all that runs in the background.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BackgroundWork {
    pub kinds: Vec<BackgroundKind>,
    pub since: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum BackgroundWait {
    Waiting { r#for: String, since: Time, until: Option<Time> },
    Interrupted { r#for: String, reason: Interruption, at: Time },
}

/// How work ended without waking the agent that had left it running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Interruption {
    /// The work itself failed, as a machine that did not change yet says it.
    Error,
    Cancelled,
    NoLongerReported,
    SessionEnded,
    CoreRestarted,
}

impl Interruption {
    /// Why it did, for whoever reads it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Error => "the task failed",
            Self::Cancelled => "the task was cancelled",
            Self::NoLongerReported => "its agent stopped reporting the task (its process ended)",
            Self::SessionEnded => "its agent process was ended",
            Self::CoreRestarted => "Boite or the PC restarted",
        }
    }
}

/// One of them as it was last seen, running or not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundRecord {
    #[serde(flatten)]
    pub task: BackgroundTask,
    pub thread_id: ThreadId,
    pub provider_id: String,
    pub session_generation: u64,
    /// The turn that started it.
    pub parent_turn_id: Option<TurnId>,
    /// The last turn that ended while it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint_turn_id: Option<TurnId>,
    pub state: BackgroundState,
    pub observed_at: Time,
    pub finished_at: Option<Time>,
    pub reason: Option<BackgroundEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundState {
    Running,
    Completed,
    Error,
    Cancelled,
    /// Its agent no longer tells of it, and did not say how it went.
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackgroundEnd {
    ProviderReported,
    NoLongerReported,
    SessionEnded,
    CoreRestarted,
}
