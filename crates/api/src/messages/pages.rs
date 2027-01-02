use super::{Light, Message};
use crate::{Json, MessageId, ThreadId, none, turns::Turn};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<MessageId>,
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<MessageId>,
    /// From this message of the conversation on, counted from the first.
    #[serde(default, skip_serializing_if = "none")]
    pub from: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_bytes: Option<usize>,
    #[serde(flatten)]
    pub light: Light,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindParams {
    pub thread_id: ThreadId,
    pub query: String,
    /// Only what was said before this message: the `before` of the last answer.
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<MessageId>,
}

/// The messages that have every word of a text, wherever they stand, oldest first. They have all that a page shows the
/// words of, and a part that is nothing of it is an empty reasoning, so that the others keep their places.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Findings {
    pub messages: Vec<Json<Message>>,
    /// How many messages of the conversation come before each.
    pub offsets: Vec<usize>,
    /// Where to go on, towards the first message. `null` once all of them were read.
    pub before: Option<MessageId>,
}

/// The start of all that a person said in a conversation, oldest first, for whoever has only a page of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PromptsAnswer {
    pub prompts: Vec<Prompt>,
}

/// The start of what a message says, on one line. One that is only files says nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    pub id: MessageId,
    pub text: String,
}

/// A run of messages, oldest first. `before` and `after` name where the pages next to it start: `null` at an end, and
/// `before` in a page that was asked for `after` a message.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub messages: Vec<Json<Message>>,
    pub before: Option<MessageId>,
    pub after: Option<MessageId>,
    /// Those of the messages, and whatever still waits.
    pub turns: Vec<Turn>,
    /// How many messages come before the page.
    pub offset: usize,
}
