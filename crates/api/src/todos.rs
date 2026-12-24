//! What there is to do in a project: cards that a person and the agents of all its conversations share.

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, Done, Json, ProjectId, ThreadId, Time,
    call::{events, methods},
    none,
    plugins::Actor,
    threads::ThreadParams,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    pub id: String,
    pub project_id: ProjectId,
    pub text: String,
    pub status: TodoStatus,
    /// The conversation it was last changed from.
    pub thread_id: Option<ThreadId>,
    /// The plugin that last changed it.
    #[serde(default, skip_serializing_if = "none")]
    pub plugin: Option<Actor>,
    pub created_at: Time,
    pub updated_at: Time,
}

/// In the order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TodoStatus {
    Open,
    /// An agent says it is done, and the person has not confirmed it.
    Claimed,
    Done,
}

methods! {
    List = "todos.list" (ThreadParams) -> Vec<Todo>, DEVICE | AGENT;
    Add = "todos.add" (AddParams) -> Todo, DEVICE | AGENT;
    Update = "todos.update" (UpdateParams) -> Todo, DEVICE | AGENT;
    Remove = "todos.remove" (RemoveParams) -> Done, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddParams {
    pub thread_id: ThreadId,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateParams {
    pub thread_id: ThreadId,
    pub todo_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<Json<TodoStatus>>,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveParams {
    pub thread_id: ThreadId,
    pub todo_id: String,
}

events! {
    Updated = "todos.updated", |_| Everyone, DEVICE | AGENT;
}

/// All of a project, after any change.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Updated {
    pub project_id: ProjectId,
    pub todos: Vec<Todo>,
}
