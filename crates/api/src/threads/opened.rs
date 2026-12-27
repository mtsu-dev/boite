//! A conversation as a client opens it: its row, and a page of what was said.

use super::{BackgroundRecord, BackgroundTask, Command, Thread};
use crate::{
    Json, MessageId, ThreadId,
    activity::{Activity, Suggestion},
    json::split,
    messages::{Channels, Light, Message},
    none,
    permissions::Permission,
    questions::Question,
    rules::{ProofHash, SomeId, Whole},
    trace::MemoryEvent,
    turns::Turn,
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, MapAccess, Unexpected, Visitor, value::MapAccessDeserializer},
};
use std::fmt;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    pub thread_id: ThreadId,
    /// The message that a person was reading. Without it, or when it is none of this conversation, the page is the last one.
    #[serde(default, skip_serializing_if = "none")]
    pub around: Option<SomeId>,
    /// How many messages at most.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_bytes: Option<usize>,
    /// Only from this message on, when all of that fits. The client keeps what it holds before it.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<SomeId>,
    /// Asks for a proof of what is answered, or shows the one that a client was given with what it holds.
    #[serde(default, skip_serializing_if = "none")]
    pub sync: Option<Sync>,
    /// Present when a person opens it, rather than a client that only looks.
    #[serde(default, skip_serializing_if = "none")]
    pub open: Option<Open>,
    /// What the client hears of the messages that are written there, once it opened it. Without it, everything.
    #[serde(default, skip_serializing_if = "none")]
    pub channels: Option<Channels>,
    /// Also what it hears of them.
    #[serde(flatten)]
    pub light: Light,
}

impl GetParams {
    /// The last page, light.
    pub fn page(thread_id: ThreadId) -> Self {
        let (around, limit, max_bytes, after, sync, open, channels) = (None, None, None, None, None, None, None);
        Self { thread_id, around, limit, max_bytes, after, sync, open, channels, light: Light::PAGE }
    }
}

/// `true`, or a [`Proof`].
#[derive(Clone, Debug, PartialEq)]
pub enum Sync {
    Asked,
    Held(Proof),
}

/// What a client holds of the end of a conversation, by a hash that only the core can make.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proof {
    /// The first message that may still change. All before it is over.
    pub from: SomeId,
    pub hash: ProofHash,
    /// The same of the messages held before that one.
    #[serde(default, skip_serializing_if = "none")]
    pub prefix: Option<Prefix>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefix {
    pub first: SomeId,
    pub count: Whole<0, 200>,
    pub hash: ProofHash,
}

impl Serialize for Sync {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Asked => to.serialize_bool(true),
            Self::Held(proof) => proof.serialize(to),
        }
    }
}

impl<'de> Deserialize<'de> for Sync {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Either;
        impl<'de> Visitor<'de> for Either {
            type Value = Sync;

            fn expecting(&self, to: &mut fmt::Formatter) -> fmt::Result {
                to.write_str("true or a resume proof")
            }

            fn visit_bool<E: Error>(self, asked: bool) -> Result<Sync, E> {
                if asked { Ok(Sync::Asked) } else { Err(E::invalid_value(Unexpected::Bool(false), &self)) }
            }

            fn visit_map<A: MapAccess<'de>>(self, held: A) -> Result<Sync, A::Error> {
                Proof::deserialize(MapAccessDeserializer::new(held)).map(Sync::Held)
            }
        }
        from.deserialize_any(Either)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    /// The conversation it replaces on screen, whose events stop.
    #[serde(default, skip_serializing_if = "none")]
    pub previous: Option<SomeId>,
    #[serde(default)]
    pub mark_read: bool,
    /// Whether the answer has what waits on a person there. It does unless this is `false`.
    #[serde(default, skip_serializing_if = "none")]
    pub requests: Option<bool>,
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
    /// The first of the messages, for a client that asked only for those [after](GetParams::after) what it holds.
    #[serde(default, skip_serializing_if = "none")]
    pub messages_from: Option<MessageId>,
    #[serde(default, skip_serializing_if = "none")]
    pub messages_sync: Option<Proof>,
    /// `true` when the client holds these already, and gets none.
    #[serde(default, skip_serializing_if = "none")]
    pub messages_unchanged: Option<bool>,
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
    #[serde(default, skip_serializing_if = "none")]
    pub permissions: Option<Vec<Permission>>,
    #[serde(default, skip_serializing_if = "none")]
    pub questions: Option<Vec<Question>>,
}
