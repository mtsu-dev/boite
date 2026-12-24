//! What two machines say to each other about a mochi of one that looks after the projects of the other. Any version of
//! Boite may be at the other end, so none of these shapes can change.

use api::{
    MochiId, ProjectId, QuestionId, ThreadId,
    context::Asked as Context,
    is_false, none,
    residents::{Action, Row},
    threads::ThreadStatus,
    turns::TurnStatus,
    worktrees::FolderAction,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::team::far::wire::Runs;

/// Who a mochi is, and what it follows there. `v` puts all that one machine says of its mochis in order.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lease {
    pub agent_id: MochiId,
    /// Its conversation, which its letters come from.
    pub thread_id: ThreadId,
    pub name: String,
    /// What older versions gave it, project by project. Now it has them [all](Self::all).
    #[serde(default)]
    pub project_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub all: bool,
    /// What wakes it.
    #[serde(default)]
    pub watched: Vec<ThreadId>,
    /// What it only wrote to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched: Vec<ThreadId>,
    /// What it took off its desk, and in which version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<ThreadId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped_at: Vec<i64>,
    pub v: i64,
}

impl Lease {
    /// Whether it took a conversation off its desk after version `v`.
    pub fn let_go(&self, thread: ThreadId, v: i64) -> bool {
        let place = self.dropped.iter().position(|dropped| *dropped == thread);
        place.is_some_and(|place| self.dropped_at.get(place).is_none_or(|at| *at > v))
    }
}

/// `bot.lease`: all those of a machine, or the next page of the answer.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Leases {
    pub v: i64,
    #[serde(default, skip_serializing_if = "none")]
    pub leases: Option<Vec<Lease>>,
    #[serde(default, skip_serializing_if = "none")]
    pub desk_cursor: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Page {
    pub revision: i64,
    #[serde(skip_serializing_if = "none")]
    pub projects: Option<Vec<Named>>,
    /// For versions of Boite that this one gives nothing.
    pub rows: Vec<Value>,
    pub desk_rows: Vec<Placed>,
    pub started: Vec<Began>,
    #[serde(skip_serializing_if = "none")]
    pub desk_cursor: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize)]
pub struct Placed {
    pub agents: Vec<MochiId>,
    pub row: Row,
    #[serde(default, skip_serializing_if = "is_false")]
    pub purged: bool,
}

/// A conversation that a mochi started there, which its machine may not know.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Began {
    pub agent_id: MochiId,
    pub row: Row,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Threads {
    pub lease: Lease,
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
    /// Only whether it may work in that project.
    #[serde(default, skip_serializing_if = "is_false")]
    pub check_only: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Rows {
    May(bool),
    Are(Vec<Row>),
}

#[derive(Serialize, Deserialize)]
pub struct Thread {
    pub lease: Lease,
    pub target: ThreadId,
}

#[derive(Serialize, Deserialize)]
pub struct Act {
    pub lease: Lease,
    pub target: ThreadId,
    pub action: Action,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub recovery: Option<FolderAction>,
}

/// How a conversation stands after that.
#[derive(Serialize, Deserialize)]
pub struct Done {
    #[serde(default, skip_serializing_if = "none")]
    pub ok: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub thread: Option<Row>,
    #[serde(default)]
    pub revision: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub lease: Lease,
    pub target: ThreadId,
    pub question_id: QuestionId,
    pub option_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Send {
    pub lease: Lease,
    pub target: ThreadId,
    pub text: String,
    /// The name of the letter. The same again is the same one.
    pub id: String,
}

#[derive(Serialize, Deserialize)]
pub struct Sent {
    pub id: String,
    pub status: String,
    /// It is not on the desk of a mochi that took it off meanwhile.
    #[serde(default, skip_serializing_if = "none")]
    pub followed: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub thread: Option<Row>,
    #[serde(default)]
    pub revision: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    pub lease: Lease,
    pub project: String,
    pub prompt: String,
    pub title: String,
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Context>,
    pub request_id: String,
    pub agent: Runs,
}

/// What is left of the answer to one that started when its project was taken back meanwhile.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Withdrawn {
    pub started: bool,
    pub withdrawn: bool,
}

/// `bot.event`. Each is read by itself: one that makes no sense does not keep the others from being heard.
#[derive(Serialize, Deserialize)]
pub struct Events {
    pub events: Vec<Value>,
    #[serde(default)]
    pub revision: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Turn,
    Ask,
    Permission,
    /// Only how the conversation stands.
    Row,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub agent_id: MochiId,
    pub kind: Kind,
    /// The same again is the same news.
    pub key: String,
    pub row: Row,
    #[serde(default, skip_serializing_if = "is_false")]
    pub started: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub purged: bool,
    #[serde(flatten)]
    pub what: What,
}

/// What it was, for the kinds that say more than the row.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct What {
    #[serde(skip_serializing_if = "none")]
    pub status: Option<TurnStatus>,
    #[serde(skip_serializing_if = "none")]
    pub answer: Option<String>,
    /// The turn answered that mochi.
    #[serde(skip_serializing_if = "is_false")]
    pub mochi: bool,
    #[serde(skip_serializing_if = "none")]
    pub question: Option<Question>,
    #[serde(skip_serializing_if = "none")]
    pub permission: Option<Permission>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub options: Vec<Choice>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Permission {
    pub tool: String,
    pub description: Option<String>,
}

/// `bot.roster`: the mochis of the machine that asks, and of the one that answers.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Cards {
    pub mochis: Vec<Card>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub name: String,
    /// Its role.
    pub domain: String,
    pub thread_id: ThreadId,
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub paused: bool,
}

/// All that is said of a conversation that a mochi may no longer see.
pub fn hidden(id: ThreadId) -> Row {
    Row {
        id,
        title: String::new(),
        project_id: None::<ProjectId>,
        project: None,
        status: ThreadStatus::Idle,
        archived: false,
        done: None,
        branch: None,
        questions: 0,
        permissions: 0,
        pull_request: None,
        updated_at: api::Time(0),
        last_completed_at: None,
        folder_gone: None,
        machine: None,
    }
}
