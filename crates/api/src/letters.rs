//! Letters: what one agent writes to another, and what the core tells a parent of its children.

use crate::{ThreadId, Time, none, threads::ThreadStatus};
use serde::{Deserialize, Serialize};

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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    User,
    #[default]
    Agent,
    /// How a turn of a child ended.
    Result,
    /// What a child waits for.
    Question,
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
    pub thread_id: ThreadId,
}

/// Who wrote, as it was then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Correspondent {
    pub core_id: String,
    pub thread_id: ThreadId,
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
}

/// How much agents may say to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Brief,
    Team,
}
