//! Going back in a conversation, and going on from a point of it in another one.

use crate::{
    Audience::Watchers,
    DEVICE, Json, MessageId, ThreadId, TurnId,
    call::{events, methods},
    messages::Attachment,
    none,
    threads::{Snapshot, Thread},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

methods! {
    /// Takes a prompt and all that follows it out of the conversation, and gives the prompt back to be edited.
    Rewind = "threads.rewind" (RewindParams) -> Rewound, DEVICE;
    /// Puts back what the last rewind with `keep` took out, until something else is said.
    Unrewind = "threads.unrewind" (PointParams) -> Unrewound, DEVICE;
    /// Another conversation, with a copy of this one up to a message.
    Fork = "threads.fork" (ForkParams) -> Json<Thread>, DEVICE;
}

/// A message of a conversation.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointParams {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RewindParams {
    #[serde(flatten)]
    pub point: PointParams,
    #[serde(default)]
    pub keep: bool,
    /// The prompt that takes its place has pictures: nothing goes where its agent would not take them.
    #[serde(default)]
    pub images: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ForkParams {
    #[serde(flatten)]
    pub point: PointParams,
    /// In a Git worktree of its own.
    #[serde(default)]
    pub worktree: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rewound {
    pub thread: Json<Snapshot>,
    pub prompt: String,
    pub attachments: Vec<Attachment>,
    pub preview_references: Vec<Value>,
    pub session: Memory,
    /// Absent where nothing keeps a copy of them.
    #[serde(default, skip_serializing_if = "none")]
    pub files: Option<Files>,
}

/// How an agent knows what was said before the point it goes on from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Memory {
    /// It goes back in its own conversation.
    Native,
    /// It starts another, and is told.
    Seeded,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unrewound {
    pub thread: Json<Snapshot>,
    pub files: Files,
}

/// What became of the files that the messages were about.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Files {
    pub status: FilesStatus,
    pub count: usize,
    /// Why they stay as they are.
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
    /// Because an agent works there.
    #[serde(default, skip_serializing_if = "none")]
    pub busy: Option<bool>,
    /// Those that git itself changed meanwhile, which stay as they are and do not count.
    #[serde(default, skip_serializing_if = "none")]
    pub git: Option<GitFiles>,
}

/// Files that a pull, a checkout or a rebase changed during the turns that went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFiles {
    /// Only git changed them.
    pub kept: usize,
    /// Somebody else changed them too, or wrote them once the turn was over.
    pub refused: usize,
    /// The first of these, from the folder of the conversation.
    pub refused_paths: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilesStatus {
    Restored,
    #[default]
    Unchanged,
    Unavailable,
}

/// Where a conversation was forked from.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkOrigin {
    pub thread_id: ThreadId,
    pub message_id: Option<MessageId>,
    pub turn_id: Option<TurnId>,
    pub mode: Memory,
}

events! {
    /// This message and all that follow it left the conversation.
    Truncated = "message.truncated", |event| Watchers(event.0.thread_id), DEVICE;
    /// They are back.
    Restored = "message.restored", |event| Watchers(event.0.thread_id), DEVICE;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Truncated(pub PointParams);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Restored(pub PointParams);

/// The end of a turn in the agent's own conversation: what is said after it can be taken back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub session_id: String,
    pub entry: String,
}
