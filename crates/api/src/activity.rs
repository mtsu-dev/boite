//! What a conversation is up to, beside what is said in it: the agent's own to-do list, and what a person might ask next.

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, ThreadId, Time, TurnId,
    call::{events, methods},
    threads::{Task, ThreadParams},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    /// Goals and loops: this core has none yet.
    pub goal: Option<Value>,
    pub r#loop: Option<Value>,
    pub tasks: Vec<Task>,
    /// All of it was done when the person asked for something else.
    pub tasks_dismissed: bool,
}

/// What the agent thinks the person will say next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// The turn it follows.
    pub turn_id: TurnId,
    pub text: String,
    pub at: Time,
}

methods! {
    TasksGet = "threads.tasks.get" (ThreadParams) -> Vec<Task>, AGENT;
    TasksSet = "threads.tasks.set" (TasksParams) -> Activity, AGENT;
    TasksChange = "threads.tasks.change" (ChangeParams) -> Activity, AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TasksParams {
    pub thread_id: ThreadId,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeParams {
    pub thread_id: ThreadId,
    #[serde(flatten)]
    pub change: Change,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Change {
    Add { text: String },
    Start { id: String },
    Done { id: String },
    Remove { id: String },
    Clear,
}

events! {
    ActivityChanged = "thread.activity", |event| Watchers(event.thread_id), DEVICE | AGENT;
    SuggestionChanged = "thread.suggestion", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityChanged {
    pub thread_id: ThreadId,
    pub activity: Activity,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionChanged {
    pub thread_id: ThreadId,
    pub suggestion: Option<Suggestion>,
}
