//! Turns: one prompt, and the work it starts.

mod quiet;
mod request;

pub use quiet::*;
pub use request::*;

use crate::{
    AccountId,
    Audience::About,
    Cancelled, DEVICE, Stopped, ThreadId, Time, TurnId,
    branches::Checkpoint,
    call::{events, methods},
    messages::Attachment,
    none,
    rules::given,
    threads::{PermissionMode, ThreadParams},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ops::Add;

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
    /// The core was away for so long that a person has to say whether it still goes.
    #[serde(default, skip_serializing_if = "none")]
    pub queue_hold: Option<QueueHold>,
    pub execution: Execution,
    #[serde(default, skip_serializing_if = "none")]
    pub checkpoint: Option<Checkpoint>,
    /// Whether a turn that a [mochi](crate::mochis) began by itself has nothing for its person to read. `false` where it
    /// said so and something new waits for them. Absent when it did not say so.
    #[serde(default, skip_serializing_if = "none")]
    pub quiet: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub switched: Option<Switch>,
    /// For how many milliseconds it stood on a person. Absent when it did not.
    #[serde(default, skip_serializing_if = "none")]
    pub waited: Option<u64>,
}

/// It runs on something else than the turn before it, which the conversation shows above its first message.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Switch {
    pub from: Side,
    pub to: Side,
    /// What another account or agent was told of the conversation, when there was something to tell.
    #[serde(default, skip_serializing_if = "none")]
    pub handover: Option<Handover>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    /// How the account was called then: it may be gone since.
    pub account: String,
}

/// How many messages were told whole, shortened and not at all, and how many letters that made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Handover {
    pub session: Given,
    pub full: usize,
    pub cut: usize,
    pub omitted: usize,
    pub chars: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Given {
    /// A new session, which knew nothing.
    #[default]
    Fresh,
    /// The one its account left, which knew all but this.
    Resumed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct QueueHold {
    pub reason: HoldReason,
    pub since: Time,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HoldReason {
    CoreRestarted,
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
    /// `true` for one that was sent with choices of its own: what the conversation changes to is not for it.
    #[serde(default, skip_serializing_if = "none")]
    pub frozen_selection: Option<bool>,
    /// The model that answered, when it is not the one asked for.
    #[serde(default, skip_serializing_if = "none")]
    pub effective_model: Option<String>,
    /// What the turn is for, when it is not a person's prompt.
    #[serde(default, skip_serializing_if = "none")]
    pub operation: Option<Operation>,
    /// `true` for a compaction nobody asked for.
    #[serde(default, skip_serializing_if = "none")]
    pub automatic: Option<bool>,
    /// `true` for news that waits for the morning brief of a persistent agent.
    #[serde(default, skip_serializing_if = "none")]
    pub defer_notification: Option<bool>,
    /// `true` when another agent wrote to one at rest. It is a request of its own, whatever its operation says.
    #[serde(default, skip_serializing_if = "none")]
    pub opens_request: Option<bool>,
    /// `true` for a look at what an agent had left running when it ended.
    #[serde(default, skip_serializing_if = "none")]
    pub background_recovery: Option<bool>,
    /// The conversation of the agent that has what this turn was told, when it stopped it for a message that waited. A
    /// later process may find that conversation as it was before.
    #[serde(default, skip_serializing_if = "none")]
    pub queued_input_session: Option<String>,
    /// `true` when it was stopped for such a message and did not say that it had been.
    #[serde(default, skip_serializing_if = "none")]
    pub queued_input_interrupted: Option<bool>,
    /// `true` when the check of a routine failed before it: that is told, whatever its answer says.
    #[serde(default, skip_serializing_if = "none")]
    pub check_failed: Option<bool>,
    /// The effort and the speed it began with, once others reached it on the way.
    #[serde(default, skip_serializing_if = "none")]
    pub started_on: Option<StartedOn>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedOn {
    pub effort: Option<String>,
    pub speed: Option<String>,
}

/// What a turn that runs is on changed before its agent was told, or what its agent was told of the conversation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Switched {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub switched: Option<Switch>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub effort: Option<Option<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Operation {
    Compact,
    /// The agent went on by itself, because of something it left running or a moment it had set.
    Background,
    /// It goes on with a turn that was cut.
    Resume,
    /// Something changed on a pull request it watches, or all of them are merged.
    #[serde(rename = "pull-request")]
    PullRequest,
    /// It has letters to read, or a task from the conversation that started this one.
    Delegation,
    /// Another conversation wrote to it.
    Coordination,
    /// It keeps what the provider remembers of the conversation from going cold.
    Keepalive,
    /// The moment of something that a persistent agent does regularly.
    Routine,
    /// Something happened that a persistent agent follows.
    Event,
}

/// What the core will try again by itself, and when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Retry {
    pub kind: RetryKind,
    pub turn_id: TurnId,
    pub at: Time,
    /// From 1.
    pub attempt: usize,
    pub attempts: usize,
    pub resets_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RetryKind {
    /// The provider had no room. The same turn waits, still running.
    Capacity,
    /// The plan was used up. Another turn goes on once it is back.
    UsageLimit,
    /// The agent went away under the turn. Another turn goes on.
    AutoContinue,
}

/// The last turn of a conversation, which a person can go on with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub turn_id: TurnId,
    pub kind: RecoveryKind,
    /// `Some(None)` is a limit that nobody knows the end of.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub resets_at: Option<Option<Time>>,
    #[serde(default, skip_serializing_if = "none")]
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecoveryKind {
    UsageLimit,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// How many of those written are kept for an hour, where the provider asks more for that.
    #[serde(default, skip_serializing_if = "none")]
    pub cache_write_hour_tokens: Option<u64>,
    pub cost_usd_equivalent: Option<f64>,
    /// 1 on what a turn used: each count has tokens no other has. A sum does not say it.
    #[serde(default, skip_serializing_if = "none")]
    pub buckets: Option<u8>,
}

impl Usage {
    /// All that the provider worked on, what it remembered included.
    pub fn tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens + self.cache_read_tokens + self.cache_write_tokens
    }
}

impl Add for Usage {
    type Output = Self;

    fn add(self, more: Self) -> Self {
        fn both<T: Add<Output = T>>(one: Option<T>, other: Option<T>) -> Option<T> {
            match (one, other) {
                (Some(one), Some(other)) => Some(one + other),
                (one, other) => one.or(other),
            }
        }
        Self {
            input_tokens: self.input_tokens + more.input_tokens,
            output_tokens: self.output_tokens + more.output_tokens,
            cache_read_tokens: self.cache_read_tokens + more.cache_read_tokens,
            cache_write_tokens: self.cache_write_tokens + more.cache_write_tokens,
            cache_write_hour_tokens: both(self.cache_write_hour_tokens, more.cache_write_hour_tokens),
            cost_usd_equivalent: both(self.cost_usd_equivalent, more.cost_usd_equivalent),
            buckets: None,
        }
    }
}

methods! {
    /// Queues a prompt. It starts at once when nothing else runs in the conversation.
    Start = "turns.start" (StartParams) -> Turn, DEVICE;
    /// Adds to the prompt of a turn that is running.
    Steer = "turns.steer" (SteerParams) -> Steered, DEVICE;
    Stop = "turns.stop" (StopParams) -> Stopped, DEVICE;
    /// Sends a prompt that was [held](QueueHold), or gives it up.
    Recover = "turns.recover" (RecoverParams) -> Turn, DEVICE;
    /// Goes on with the last turn, which failed or was cut.
    Resume = "turns.resume" (ResumeParams) -> Turn, DEVICE;
    /// Gives up what the core would have [tried again](Retry).
    CancelRetry = "turns.cancelRetry" (ThreadParams) -> Cancelled, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartParams {
    pub thread_id: ThreadId,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Which of them were sent ahead of the prompt, and are empty here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachment_ids: Vec<Option<String>>,
    /// What the prompt points at in a page or a design, as [`crate::references`] has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_references: Vec<Value>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_references: Vec<Value>,
    pub client_request_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_selection_version: Option<u64>,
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
#[serde(rename_all = "camelCase")]
pub struct RecoverParams {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub action: Held,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Held {
    Resume,
    Discard,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeParams {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    /// Another model or effort of the same account, after its plan was used up.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub model: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub effort: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_selection_version: Option<u64>,
}

events! {
    Started = "turn.started", |event| About(event.0.thread_id), DEVICE;
    Switched = "turn.switched", |event| About(event.thread_id), DEVICE;
    Finished = "turn.finished", |event| About(event.0.thread_id), DEVICE;
    /// What waits for it can advance in a conversation that nobody looks at.
    ToolCompleted = "turn.toolCompleted", |event| About(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Started(pub Turn);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finished(pub Turn);

/// A call ended and no other runs. What is typed after it is not said together with what was typed before.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCompleted {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    /// The message and the part of that call: `msg_x:3`.
    pub boundary: String,
}
