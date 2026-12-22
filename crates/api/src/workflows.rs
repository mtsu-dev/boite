//! Workflows: a plan of steps that wait for each other, each done by a subagent of the conversation that runs it.

use crate::{
    AGENT, AccountId,
    Audience::{Everyone, Watchers},
    DEVICE, OWNER, ProjectId, RunId, ThreadId, Time,
    call::{events, methods},
    context::{Asked, ContextMode},
    none,
    team::{OwnFolder, PauseOrigin},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What a step promises to answer with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Shape {
    One(Kind),
    List(Box<[Shape; 1]>),
    /// An object with at least these keys.
    Object(BTreeMap<String, Shape>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    String,
    Number,
    Boolean,
    Any,
}

/// Something that holds or not of what steps answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    /// `step.field`, where a step that ran once per item is a list.
    pub path: String,
    #[serde(flatten)]
    pub test: Test,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Test {
    Equals(Value),
    NotEquals(Value),
    In(Vec<Value>),
    NotEmpty(bool),
    Empty(bool),
}

/// The steps from this one to the step that says so run again until the condition holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repeat {
    pub from: String,
    pub until: Condition,
    /// The first round included.
    pub max: u32,
}

/// A step, as it was planned.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Asked>,
    /// What its agent is asked, with a hole for each `{{path}}`.
    pub task: String,
    /// The steps it waits for, beside those that it reads.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<Vec<String>>,
    /// The path of a list: the step runs once per item.
    #[serde(default, skip_serializing_if = "none")]
    pub for_each: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub when: Option<Condition>,
    #[serde(default, skip_serializing_if = "none")]
    pub output: Option<Shape>,
    #[serde(default, skip_serializing_if = "none")]
    pub repeat: Option<Repeat>,
    /// What comes after it waits for the conversation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checkpoint: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    pub steps: Vec<Step>,
    /// Those that it names.
    #[serde(default, skip_serializing_if = "none")]
    pub limits: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub max_concurrent: usize,
    pub max_steps: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    Paused,
    Done,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    #[default]
    Waiting,
    Running,
    Done,
    Failed,
    Skipped,
    Stopped,
}

impl RunStatus {
    pub fn word(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

impl StepStatus {
    pub fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Stopped => "stopped",
        }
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
    List = "workflows.list" (ListParams) -> Vec<Run>, DEVICE | AGENT;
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
    ListTemplates = "workflows.templates.list" (ListParams) -> Vec<Template>, DEVICE | AGENT;
    SaveTemplate = "workflows.templates.save" (SaveTemplateParams) -> Template, OWNER | AGENT;
    RemoveTemplate = "workflows.templates.remove" (RemoveTemplateParams) -> RemovedTemplate, OWNER;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub thread_id: ThreadId,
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

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RemovedTemplate {
    pub removed: bool,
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
