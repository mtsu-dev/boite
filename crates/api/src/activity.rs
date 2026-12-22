//! What a conversation is up to, beside what is said in it: the goal or the loop it goes on with by itself, the agent's
//! own to-do list, and what a person might ask next.

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, ThreadId, Time, TurnId,
    call::{events, methods},
    messages::Attachment,
    none,
    threads::{Task, ThreadParams, given},
};
use serde::{Deserialize, Serialize};
use std::ops::Not;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    pub goal: Option<Goal>,
    pub r#loop: Option<Loop>,
    pub tasks: Vec<Task>,
    /// All of it was done when the person asked for something else.
    pub tasks_dismissed: bool,
}

impl Activity {
    pub fn course(&mut self, kind: ActivityKind) -> Option<&mut Course> {
        match kind {
            ActivityKind::Goal => self.goal.as_mut().map(|goal| &mut goal.course),
            ActivityKind::Loop => self.r#loop.as_mut().map(|it| &mut it.course),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityKind {
    Goal,
    Loop,
}

/// Which turn of a goal or a loop a turn is, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityTurn {
    pub kind: ActivityKind,
    pub iteration: u32,
}

/// Something to reach, however many turns it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    pub objective: String,
    #[serde(flatten)]
    pub course: Course,
    /// It was reached before the person asked for something else.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub dismissed: bool,
    /// Its agent waits for the person, whose next prompt sets it going again.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub blocked: bool,
}

/// The same prompt, time after time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loop {
    pub prompt: String,
    /// From the end of one to the start of the next.
    pub interval_ms: u64,
    pub max_iterations: Option<u32>,
    #[serde(flatten)]
    pub course: Course,
    pub next_run_at: Option<Time>,
    /// The last ones, oldest first.
    pub history: Vec<Iteration>,
}

/// How far a goal or a loop has come.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Course {
    pub status: CourseStatus,
    /// How many turns it has started.
    pub iterations: u32,
    /// Why it is paused, when no person wanted it to be.
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CourseStatus {
    Active,
    Paused,
    Complete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Iteration {
    pub iteration: u32,
    pub turn_id: TurnId,
    pub status: IterationStatus,
    pub summary: String,
    pub started_at: Time,
    pub finished_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IterationStatus {
    Running,
    Done,
    Error,
    Stopped,
}

/// What a row says of a goal and a loop that a person can pause or resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controls {
    #[serde(default, skip_serializing_if = "none")]
    pub goal: Option<CourseStatus>,
    #[serde(default, skip_serializing_if = "none")]
    pub r#loop: Option<CourseStatus>,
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
    SetActivity = "threads.activity.set" (SetActivityParams) -> Activity, DEVICE;
    ControlActivity = "threads.activity.control" (ControlParams) -> Activity, DEVICE;
    TasksGet = "threads.tasks.get" (ThreadParams) -> Vec<Task>, AGENT;
    TasksSet = "threads.tasks.set" (TasksParams) -> Activity, AGENT;
    TasksChange = "threads.tasks.change" (ChangeParams) -> Activity, AGENT;
}

/// `null` removes what an absent field leaves alone.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetActivityParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none", with = "given")]
    pub goal: Option<Option<NewGoal>>,
    #[serde(default, skip_serializing_if = "none", with = "given")]
    pub r#loop: Option<Option<NewLoop>>,
    /// Told with the first turn.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewGoal {
    pub objective: String,
    #[serde(default)]
    pub only_if_missing: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewLoop {
    pub prompt: String,
    pub interval_ms: u64,
    #[serde(default)]
    pub max_iterations: Option<u32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlParams {
    pub thread_id: ThreadId,
    pub kind: ActivityKind,
    pub action: Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Control {
    Pause,
    Resume,
    Remove,
    /// Only a goal: a person finds it reached.
    Complete,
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
