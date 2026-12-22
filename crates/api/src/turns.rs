//! Turns: one prompt, and the work it starts.

use crate::{
    AccountId,
    Audience::{Everyone, Watchers},
    DEVICE, ThreadId, Time, TurnId,
    branches::Checkpoint,
    call::{events, methods},
    messages::Attachment,
    none,
    threads::PermissionMode,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: TurnId,
    pub thread_id: ThreadId,
    pub status: TurnStatus,
    pub queued_at: Time,
    pub started_at: Option<Time>,
    pub finished_at: Option<Time>,
    pub usage: Option<Usage>,
    pub error: Option<String>,
    pub execution: Execution,
    #[serde(default, skip_serializing_if = "none")]
    pub checkpoint: Option<Checkpoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    Queued,
    Running,
    Done,
    /// By a person.
    Stopped,
    Error,
}

/// What the turn runs on: the choices of the conversation when it was queued, whatever they become later.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Execution {
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub permission_mode: PermissionMode,
    pub session_id: Option<String>,
    pub session_generation: u64,
    pub selection_version: u64,
    /// The model that answered, when it is not the one asked for.
    #[serde(default, skip_serializing_if = "none")]
    pub effective_model: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd_equivalent: Option<f64>,
}

methods! {
    /// Queues a prompt. It starts at once when nothing else runs in the conversation.
    Start = "turns.start" (StartParams) -> Turn, DEVICE;
    /// Adds to the prompt of a turn that is running.
    Steer = "turns.steer" (SteerParams) -> Steered, DEVICE;
    Stop = "turns.stop" (StopParams) -> Stopped, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartParams {
    pub thread_id: ThreadId,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// The choices the person had on screen. The prompt is refused when they are no longer the current ones.
    #[serde(default, skip_serializing_if = "none")]
    pub expected_selection_version: Option<u64>,
    /// The same request twice is one turn: a client that lost the answer asks again.
    #[serde(default, skip_serializing_if = "none")]
    pub client_request_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteerParams {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    pub client_request_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Steered {
    /// `false` when the turn ended first: the prompt is the client's again.
    pub accepted: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_turn_id: Option<TurnId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Stopped {
    pub stopped: bool,
}

events! {
    Started = "turn.started", |event| Watchers(event.0.thread_id), DEVICE;
    Finished = "turn.finished", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Started(pub Turn);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finished(pub Turn);
