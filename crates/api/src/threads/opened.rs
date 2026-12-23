//! A conversation as a client opens it: its row, and a page of what was said.

use super::{BackgroundRecord, BackgroundTask, Command, Thread};
use crate::{
    Json, MessageId, ThreadId,
    activity::{Activity, Suggestion},
    json::split,
    messages::Message,
    none,
    permissions::Permission,
    questions::Question,
    trace::MemoryEvent,
    turns::Turn,
};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    pub thread_id: ThreadId,
    /// The message that a person was reading. Without it, the page is the last one.
    #[serde(default, skip_serializing_if = "none")]
    pub around: Option<MessageId>,
    /// How many messages at most.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_bytes: Option<usize>,
    /// Present when a person opens it, rather than a client that only looks.
    #[serde(default, skip_serializing_if = "none")]
    pub open: Option<Open>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    /// The conversation it replaces on screen, whose events stop.
    #[serde(default, skip_serializing_if = "none")]
    pub previous: Option<ThreadId>,
    #[serde(default)]
    pub mark_read: bool,
}

/// A conversation as a client opens it: its row, and what it shows.
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    #[serde(flatten)]
    pub thread: Thread,
    #[serde(flatten)]
    pub shown: Shown,
}

impl<'de> Deserialize<'de> for Snapshot {
    fn deserialize<D: Deserializer<'de>>(text: D) -> Result<Self, D::Error> {
        split(text).map(|(thread, shown)| Self { thread, shown })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub messages: Vec<Json<Message>>,
    /// Where the page before this one ends, `null` when these are the first messages.
    pub messages_before: Option<MessageId>,
    /// Where the page after this one starts, unless these are the last messages.
    #[serde(default, skip_serializing_if = "none")]
    pub messages_after: Option<MessageId>,
    /// How many messages come before these.
    #[serde(default)]
    pub message_offset: usize,
    pub turns: Vec<Turn>,
    pub commands: Vec<Command>,
    #[serde(default)]
    pub background: Vec<BackgroundTask>,
    #[serde(default)]
    pub background_history: Vec<BackgroundRecord>,
    #[serde(default)]
    pub activity: Activity,
    #[serde(default)]
    pub suggestion: Option<Suggestion>,
    /// What was stopped here for its memory.
    #[serde(default)]
    pub memory_events: Vec<MemoryEvent>,
    /// Only for a client that [opens](GetParams::open) it, which takes this for its subscription.
    #[serde(default, skip_serializing_if = "none")]
    pub opened: Option<Opened>,
}

/// What waits on a person in the conversation.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Opened {
    pub permissions: Vec<Permission>,
    pub questions: Vec<Question>,
}
