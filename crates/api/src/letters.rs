//! Letters: what one agent writes to another, and what the core tells a parent of its children.

use crate::{ThreadId, Time, contacts::Outside, is_false, none, shared::ThreadRef, threads::ThreadStatus};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// The name an agent of this core has in a letter, where one of another machine has that of its core.
pub const HERE: &str = "local";
/// When a letter that never goes stale expires: the largest number a client reads exactly.
pub const NEVER: Time = Time(9_007_199_254_740_991);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Letter {
    pub id: String,
    #[serde(default)]
    pub origin: Origin,
    /// The turn it tells of ended on work that will wake its agent: the result is still to come.
    #[serde(default, skip_serializing_if = "none")]
    pub checkpoint: Option<bool>,
    /// The child still watches a pull request, and this answers its news: it is shown, and wakes nobody.
    #[serde(default, skip_serializing_if = "none")]
    pub quiet: Option<bool>,
    pub from: Correspondent,
    pub to: Address,
    pub to_title: String,
    #[serde(default, skip_serializing_if = "none")]
    pub to_project: Option<String>,
    pub to_machine: String,
    pub text: String,
    pub reply_to: Option<String>,
    pub created_at: Time,
    pub expires_at: Time,
    pub status: LetterStatus,
    /// Why it was not delivered, or not yet.
    pub error: Option<String>,
    /// The question it answered, instead of being read as a message.
    #[serde(default, skip_serializing_if = "none")]
    pub answered: Option<String>,
    /// The other end is somebody else's: what they are called, and whose machine it is.
    #[serde(default, skip_serializing_if = "none")]
    pub contact: Option<Outside>,
    /// The [association](crate::shared) that it goes by.
    #[serde(default, skip_serializing_if = "none")]
    pub shared_project_id: Option<String>,
    /// The owner read it and let it in.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_let_in: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    User,
    #[default]
    Agent,
    /// A mochi that looks after the conversation.
    Resident,
    /// How a turn of a child ended.
    Result,
    /// What a child waits for.
    Question,
    /// What became of a request to a contact, told by this core.
    Contact,
    /// A person on the machine of a contact, as that machine says.
    ContactHuman,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LetterStatus {
    /// It waits for the machine of its reader.
    Queued,
    /// It waits for its reader.
    Received,
    /// Its reader has it.
    Delivered,
    /// A turn began with it, and nobody can say whether it was read until that turn is done. It is not told again.
    Uncertain,
    /// It no longer means anything.
    Expired,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub core_id: String,
    pub thread_id: End,
}

/// A conversation as one end of a letter. One of this machine has its [id](ThreadId). Somebody else's core can write
/// others: that of a conversation it answers for in the name of its group, or of what is no conversation.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct End(String);

impl End {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The conversation it can be here.
    #[must_use]
    pub fn thread(&self) -> Option<ThreadId> {
        self.0.parse().ok()
    }

    /// What somebody else's core calls it when it is on `machine`, and another one answers for that.
    ///
    /// # Errors
    ///
    /// Says what is wrong when it is called so already, or that is the id of no machine.
    pub fn through(&self, machine: &str) -> Result<Self, String> {
        format!("{self}~{}", machine.get(..16).unwrap_or_default()).parse()
    }

    /// The id that one has there which is [called](Self::through) so.
    #[must_use]
    pub fn on(&self, machine: &str) -> Option<Self> {
        let (id, start) = self.0.split_once('~')?;
        machine.starts_with(start).then(|| Self(id.into()))
    }
}

impl FromStr for End {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (id, machine) = text.split_once('~').map_or((text, None), |(id, machine)| (id, Some(machine)));
        let is_id = (1..=128).contains(&id.len())
            && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
        let is_machine = machine.is_none_or(|machine| {
            machine.len() == 16 && machine.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        });
        if is_id && is_machine { Ok(Self(text.into())) } else { Err("expected the id of a conversation".into()) }
    }
}

impl TryFrom<String> for End {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<ThreadId> for End {
    fn from(id: ThreadId) -> Self {
        Self(id.to_string())
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl PartialEq<ThreadId> for End {
    fn eq(&self, id: &ThreadId) -> bool {
        self.thread() == Some(*id)
    }
}

/// Who wrote, as it was then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Correspondent {
    pub core_id: String,
    pub thread_id: End,
    pub title: String,
    pub machine: String,
    pub resources: String,
    pub status: ThreadStatus,
    pub mode: Mode,
    /// Said of one of another machine only, which cannot be looked up here.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub branch: Option<String>,
    /// Where it is, for one of a [shared project](crate::shared).
    #[serde(default, skip_serializing_if = "none")]
    pub shared_thread: Option<Box<ThreadRef>>,
}

/// How much agents may say to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Brief,
    Team,
}
