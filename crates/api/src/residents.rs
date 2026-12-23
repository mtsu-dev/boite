//! What a [mochi](crate::mochis) sees and does of the conversations of the projects.

use crate::{
    AGENT, Done, MochiId, ProjectId, QuestionId, ThreadId, Time,
    call::methods,
    none,
    permissions::Permission,
    pulls::Badge,
    questions::Question,
    threads::{ThreadParams, ThreadStatus, Wake},
    worktrees::FolderAction,
};
use serde::{Deserialize, Serialize};

methods! {
    View = "resident.view" (ThreadParams) -> Viewed, AGENT;
    List = "resident.threads" (ListParams) -> Vec<Row>, AGENT;
    Read = "resident.thread" (ReadParams) -> Detail, AGENT;
    /// What a person does to a conversation, but to delete it.
    Act = "resident.act" (ActParams) -> Acted, AGENT;
    Answer = "resident.answer" (AnswerParams) -> Done, AGENT;
}

/// Who calls, and the projects where it works: nobody when the caller is no mochi.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewed {
    pub agent_id: Option<MochiId>,
    pub name: Option<String>,
    pub projects: Vec<Ward>,
    /// What the mochi of the contacts may steer: the conversations it started.
    #[serde(default, skip_serializing_if = "none")]
    pub started: Option<Vec<ThreadId>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ward {
    /// With the id of its core and a `/` before it where that is another one.
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub thread_id: ThreadId,
    /// Only one, by its id or its name.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    pub thread_id: ThreadId,
    pub target: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: ThreadId,
    pub title: String,
    pub project_id: Option<ProjectId>,
    pub project: Option<String>,
    pub status: ThreadStatus,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub done: Option<bool>,
    pub branch: Option<String>,
    pub questions: usize,
    pub permissions: usize,
    pub pull_request: Option<Badge>,
    pub updated_at: Time,
    pub last_completed_at: Option<Time>,
    /// Where it worked, when that is no longer there.
    #[serde(default, skip_serializing_if = "none")]
    pub folder_gone: Option<String>,
    /// Where it is, when that is another machine.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub thread: Row,
    pub questions: Vec<Question>,
    pub permissions: Vec<Permission>,
    pub last_answer: Option<String>,
    #[serde(default)]
    pub wake: Option<Wake>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Archive,
    Done,
    Unarchive,
    Stop,
    Rename,
    Move,
    /// Out of a folder that is no longer there.
    Recover,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActParams {
    #[serde(flatten)]
    pub on: ReadParams,
    pub action: Action,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub recovery: Option<FolderAction>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Acted {
    pub thread: Row,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    #[serde(flatten)]
    pub on: ReadParams,
    pub question_id: QuestionId,
    pub option_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub skip: Option<bool>,
}
