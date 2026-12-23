//! What is told of messages as they are written.

use super::{Message, MessageState, Part};
use crate::{Audience::Watchers, DEVICE, Json, MessageId, ThreadId, call::events};
use serde::{Deserialize, Serialize};

events! {
    Started = "message.started", |event| Watchers(event.0.head.thread_id), DEVICE;
    /// Text added at the end of a text or thinking part.
    Delta = "message.delta", |event| Watchers(event.thread_id), DEVICE;
    /// A part appeared, or changed as a whole.
    PartChanged = "message.part", |event| Watchers(event.thread_id), DEVICE;
    Completed = "message.completed", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Started(pub Message);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delta {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub part_index: usize,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartChanged {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub part_index: usize,
    pub part: Json<Part>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Completed {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub state: MessageState,
}
