//! Workflows: a plan of steps that wait for each other, each done by a subagent of the conversation that runs it.

mod elsewhere;
mod plan;

pub use elsewhere::*;
pub use plan::*;

use crate::{
    AGENT, AccountId,
    Audience::{Everyone, Watchers},
    DEVICE, OWNER, ProjectId, Removed, RunId, ThreadId, Time,
    call::{events, methods},
    context::ContextMode,
    none,
    shared::{Outcome, Place, ThreadRef},
    team::{OwnFolder, PauseOrigin},
    text::words,
    threads::ThreadParams,
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

words! {
    RunStatus {
        Running = "running",
        Paused = "paused",
        Done = "done",
        Failed = "failed",
        Stopped = "stopped",
    }

    #[derive(Default)]
    StepStatus {
        #[default]
        Waiting = "waiting",
        Running = "running",
        Done = "done",
        Failed = "failed",
        Skipped = "skipped",
        Stopped = "stopped",
    }
}

/// A conversation that a retry replaced.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub thread_id: ThreadId,
    pub started_at: Option<Time>,
    pub finished_at: Option<Time>,
}

/// A step as it runs, or one item of its list.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    /// `scan`, or `review#2`.
    pub key: String,
    pub index: Option<usize>,
    /// What to know its item by.
    pub label: String,
    /// Its item, in a loop: the next round gives the same one to the same conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub item_identity: Option<String>,
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_attempts: Vec<Attempt>,
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub account_id: Option<AccountId>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub context_mode: Option<ContextMode>,
    pub usage: Option<Usage>,
    pub status: StepStatus,
    pub attempts: u32,
    /// What it has yet to be told of an answer that has not the right shape.
    #[serde(default, skip_serializing_if = "none")]
    pub output_correction: Option<String>,
    pub task: Option<String>,
    /// The start of its answer.
    pub result: Option<String>,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub started_at: Option<Time>,
    pub finished_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<OwnFolder>,
    /// Its child on another machine, for a step that names one.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<Elsewhere>,
    /// The job that it is on the machine of somebody else. It has no conversation here then.
    #[serde(default, skip_serializing_if = "none")]
    pub compute: Option<Lent>,
}

/// What is known here of a step that is done elsewhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lent {
    pub request_id: String,
    pub job_id: String,
    pub host: Place,
    pub worker: Option<ThreadRef>,
    pub result: Option<Outcome>,
}

/// A step of a run.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub title: String,
    pub profile_id: Option<String>,
    /// Every step it waits for.
    pub after: Vec<String>,
    pub for_each: Option<String>,
    pub status: StepStatus,
    pub instances: Vec<Instance>,
    pub error: Option<String>,
    pub started_at: Option<Time>,
    pub finished_at: Option<Time>,
    /// From its second round in a loop on.
    #[serde(default, skip_serializing_if = "none")]
    pub round: Option<u32>,
    /// How often it ran in the rounds before.
    #[serde(default, skip_serializing_if = "none")]
    pub spent: Option<usize>,
    /// How it ran in the last one.
    #[serde(default, skip_serializing_if = "none")]
    pub previous: Option<Vec<Instance>>,
    /// The next round starts in new conversations.
    #[serde(default, skip_serializing_if = "none")]
    pub fresh_round: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub usage: Option<Usage>,
    #[serde(default, skip_serializing_if = "none")]
    pub usage_partial: Option<bool>,
    /// Its loop had all its rounds.
    #[serde(default, skip_serializing_if = "none")]
    pub exhausted: Option<bool>,
    /// The conversation let what comes after this checkpoint start.
    #[serde(default, skip_serializing_if = "none")]
    pub continued: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchedBy {
    Agent,
    User,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: RunId,
    pub root_thread_id: ThreadId,
    pub name: String,
    pub status: RunStatus,
    pub plan: Plan,
    /// One per step of the plan, in the same order.
    pub nodes: Vec<Node>,
    pub limits: Limits,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub paused_by: Option<PauseOrigin>,
    #[serde(default, skip_serializing_if = "none")]
    pub paused_at: Option<Time>,
    pub launched_by: LaunchedBy,
    /// No plan is kept to be run again, for now.
    pub template_id: Option<String>,
    /// Whether the conversation was told how it ended.
    pub delivered: bool,
    /// Why it was not told yet of one that is over, when it has to wait for a person.
    #[serde(default, skip_serializing_if = "none")]
    pub delivery_error: Option<String>,
    /// The failures it was told of while other steps ran, as `key@finishedAt`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failures_noticed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkpoints_noticed: Vec<String>,
    pub usage: Usage,
    pub created_at: Time,
    pub updated_at: Time,
    pub finished_at: Option<Time>,
}

methods! {
    /// The runs of a conversation, or of the one a step works for, the newest first.
    List = "workflows.list" (ThreadParams) -> Vec<Run>, DEVICE | AGENT;
    Get = "workflows.get" (GetParams) -> Run, DEVICE | AGENT;
    /// Says what is wrong with a plan, or in what order its steps would run.
    Check = "workflows.check" (CheckParams) -> Checked, AGENT;
    Start = "workflows.start" (StartParams) -> Run, AGENT;
    /// Adds steps to a run that is not over.
    Extend = "workflows.extend" (ExtendParams) -> Run, AGENT;
    /// Changes a step that has not started: `null` takes a field away.
    Edit = "workflows.edit" (EditParams) -> Run, AGENT;
    Control = "workflows.control" (ControlParams) -> Run, DEVICE | AGENT;
    /// What a step answers with, from its own conversation.
    Output = "workflows.output" (OutputParams) -> Accepted, AGENT;
    /// The plans that were kept for the project of a conversation.
    ListTemplates = "workflows.templates.list" (ThreadParams) -> Vec<Template>, DEVICE | AGENT;
    SaveTemplate = "workflows.templates.save" (SaveTemplateParams) -> Template, OWNER | AGENT;
    RemoveTemplate = "workflows.templates.remove" (RemoveTemplateParams) -> Removed, OWNER;
}

/// A run is named by whatever was typed, so that an answer can say there is none.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    pub thread_id: ThreadId,
    pub run_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckParams {
    pub thread_id: ThreadId,
    pub plan: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checked {
    /// The steps that can start together, one list after the other.
    pub levels: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartParams {
    pub thread_id: ThreadId,
    pub plan: Value,
    pub request_id: String,
    /// The template that the plan came from, which the run then names.
    #[serde(default, skip_serializing_if = "none")]
    pub template_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendParams {
    pub thread_id: ThreadId,
    pub run_id: String,
    pub steps: Value,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditParams {
    pub thread_id: ThreadId,
    pub run_id: String,
    pub step: Value,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlParams {
    pub thread_id: ThreadId,
    pub run_id: String,
    pub action: Action,
    #[serde(default, skip_serializing_if = "none")]
    pub step_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Pause,
    Resume,
    Stop,
    /// Runs again what failed or was stopped, of one step or of all.
    Retry,
    /// Lets what comes after a checkpoint start.
    Continue,
    Skip,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputParams {
    pub thread_id: ThreadId,
    pub value: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    pub run_id: RunId,
    pub step: String,
}

events! {
    Changed = "workflows.changed", |event| Watchers(event.thread_id), DEVICE;
    TemplatesChanged = "workflows.changed", |_| Everyone, DEVICE;
}

/// A plan that was kept for a project, or for the conversations that have none.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub project_id: Option<ProjectId>,
    pub name: String,
    pub plan: Plan,
    pub created_at: Time,
    pub updated_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTemplateParams {
    pub thread_id: ThreadId,
    pub name: String,
    pub plan: Value,
    /// The one whose place it takes. That of the same name, when nobody says.
    #[serde(default, skip_serializing_if = "none")]
    pub template_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveTemplateParams {
    pub thread_id: ThreadId,
    pub template_id: String,
}

/// The kept plans of a project are others now.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplatesChanged {
    pub thread_id: ThreadId,
    /// Of none: empty.
    pub run_id: String,
    pub templates_project_id: Option<ProjectId>,
}

/// A run did something, for its conversation and for each of its steps'.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
    pub run_id: RunId,
}
