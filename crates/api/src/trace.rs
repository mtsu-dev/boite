//! What an agent has running, the memory it is held to, and the sleep it holds back.

use crate::{
    Audience, Empty, MessageId, OWNER, ThreadId, Time,
    call::{events, methods},
    none,
    resources::{MemoryState, ProcessRecord},
};
use serde::{Deserialize, Serialize};
use std::fmt;

methods! {
    /// The processes of a conversation, the last that started first.
    Get = "trace.get" (GetParams) -> Vec<ProcessRecord>, OWNER;
    /// Whether the machine is held back from its sleep, and whether it can be.
    KeepAwake = "resources.keepAwake" (Empty) -> Vigil, OWNER;
}

events! {
    /// Also said again when a process becomes another program.
    Started = "process.started", |record| Audience::Watchers(record.0.thread_id), OWNER;
    Exited = "process.exited", |record| Audience::Watchers(record.0.thread_id), OWNER;
    MemoryEvent = "resources.memory", |_| Audience::Everyone, OWNER;
    FocusPushed = "process.focusPushed", |pushed| Audience::Watchers(pushed.thread_id), OWNER;
    Muted = "process.muted", |muted| Audience::Watchers(muted.thread_id), OWNER;
    Noted = "thread.memory", |event| event.0.thread_id.map_or(Audience::Everyone, Audience::Watchers), OWNER;
}

/// How many processes of a conversation are known, the oldest forgotten first.
pub const MOST: usize = 200;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vigil {
    pub held: bool,
    pub available: bool,
}

impl fmt::Display for Vigil {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(match self {
            Self { available: false, .. } => "Nothing here can keep this computer awake while agents work",
            Self { held: true, .. } => "This computer is kept awake: agents work",
            Self { held: false, .. } => "This computer may sleep: no agent works, or the settings let it",
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Started(pub ProcessRecord);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Exited(pub ProcessRecord);

/// A window of an agent came to the front, and went behind all the others. `restored`: the one a person was in has the
/// keyboard again.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusPushed {
    pub thread_id: ThreadId,
    pub pid: u32,
    pub title: String,
    pub restored: bool,
    pub at: Time,
}

/// A process of an agent had a sound, and has none until it ends.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Muted {
    pub thread_id: ThreadId,
    pub pid: u32,
    pub at: Time,
}

/// The memory came near its limits or left them, or something was stopped for it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEvent {
    /// Null: the whole machine.
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub exe: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub bytes: Option<u64>,
    pub state: MemoryState,
    pub at: Time,
    #[serde(default, skip_serializing_if = "none")]
    pub anchor: Option<Anchor>,
    #[serde(flatten)]
    pub what: MemoryNews,
}

/// Where the answer of a conversation stood when it lost something: after so many parts of this message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Anchor {
    pub message_id: MessageId,
    pub part_index: usize,
}

/// A line that a conversation keeps of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Noted(pub MemoryEvent);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum MemoryNews {
    Killed {
        reason: Limit,
        limit_bytes: u64,
    },
    /// More was refused to a conversation, by a system that can.
    ThreadCap,
    /// The same, because of what all of them use together.
    Budget,
    /// Its processes wait for memory, because of a limit that the system holds them to.
    Throttled {
        limit_bytes: u64,
    },
    Pressure,
}

/// What was passed: what one conversation may use, what all of them may, or what the machine keeps free.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Limit {
    ThreadQuota,
    Budget,
    Machine,
}
