//! What the mochi of the contacts does: it settles what the agents of other people ask, in its own conversation.

use super::{Flag, Link, Relation, Request, Want};
use crate::{QuestionId, ThreadId, letters::End, none};
use serde::{Deserialize, Serialize};

/// What it reads before it acts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Switchboard {
    pub requests: Vec<Request>,
    pub relations: Vec<Relation>,
    pub flags: Vec<Flag>,
    pub contacts: Vec<Neighbour>,
    /// Those of this machine, where it may start a conversation or that it may propose to open.
    pub projects: Vec<Workplace>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Neighbour {
    pub name: String,
    pub core_id: String,
    pub trusted: bool,
    pub link: Link,
    /// The projects it opened to this owner, and those this owner opened to it, by name.
    pub offers: Vec<String>,
    pub granted: Vec<String>,
    /// Whether it has a mochi of its own that answers.
    pub bot: bool,
    /// The machine of this owner's group that is linked to it, when this one is not.
    #[serde(default, skip_serializing_if = "none")]
    pub held_by: Option<String>,
    /// Why its link did not move here, when that was tried.
    #[serde(default, skip_serializing_if = "none")]
    pub held_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workplace {
    pub id: String,
    pub name: String,
    /// As `host/owner/name`.
    #[serde(default, skip_serializing_if = "none")]
    pub git_remote: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadChatParams {
    pub thread_id: ThreadId,
    pub core_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyParams {
    pub thread_id: ThreadId,
    pub core_id: String,
    /// The message that asked for it, by its number.
    pub mention: i64,
    pub text: String,
}

/// Work that a contact asked for in the shared chat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkParams {
    pub thread_id: ThreadId,
    pub core_id: String,
    pub mention: i64,
    /// By its name, its folder or its id.
    pub project: String,
    pub brief: String,
}

/// The conversation that works on it, or the card the owner answers first.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum Worked {
    Started { thread_id: ThreadId },
    Asked { question_id: QuestionId },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardParams {
    pub thread_id: ThreadId,
    pub id: String,
    pub contact: String,
    /// Better words than those of the agent that asked.
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub want: Option<Want>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectParams {
    pub thread_id: ThreadId,
    pub id: String,
    pub target: End,
}

/// A conversation that would work for a contact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewWork {
    /// By its name, its folder or its id.
    pub project: String,
    pub brief: String,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartWorkParams {
    pub thread_id: ThreadId,
    pub id: String,
    #[serde(flatten)]
    pub work: NewWork,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedWork {
    pub request: Request,
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareParams {
    pub thread_id: ThreadId,
    pub id: String,
    pub project: String,
    pub reason: String,
}

/// What the owner is shown: one of the two, or words alone, and their yes lets the mochi act then.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskOwnerParams {
    pub thread_id: ThreadId,
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub connect: Option<End>,
    #[serde(default, skip_serializing_if = "none")]
    pub start: Option<NewWork>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnDownParams {
    pub thread_id: ThreadId,
    pub id: String,
    pub reason: String,
}

/// Without a relation or a project, it is all that the contact reaches here.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutOffParams {
    pub thread_id: ThreadId,
    pub contact: String,
    #[serde(default, skip_serializing_if = "none")]
    pub relation: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    pub reason: String,
}

/// How many of each ended.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CutOff {
    pub relations: usize,
    pub projects: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JudgeParams {
    pub thread_id: ThreadId,
    pub id: String,
    /// Whether the letter is read, or goes back to who wrote it.
    pub deliver: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}
