//! Teams: a conversation, and the subagents its agent gave work to.

mod child;

pub use child::*;

use crate::{
    AGENT, AccountId,
    Audience::Watchers,
    DEVICE, OWNER, RunId, ThreadId, Time, TurnId,
    call::{events, methods},
    context::Asked,
    letters::Letter,
    messages::NativeUpdate,
    none,
    providers::{Alias, Choice},
    threads::ThreadParams,
    turns::Usage,
};
use serde::{Deserialize, Serialize};

/// An agent that runs inside another one, or that a command of it started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Native {
    #[serde(flatten)]
    pub told: NativeUpdate,
    pub tool_id: String,
    pub started_at: Time,
    /// Its own process tells of it, not the agent that started it.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<NativeSource>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub finished_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeSource {
    Process,
}

/// The profile of a child that runs on what its parent does.
pub const CONVERSATION: &str = "conversation";

/// The one of an old child, which ran on what the owner had chosen for all of them.
pub const OWNER_DEFAULT: &str = "owner-default";

/// Something a child may run on, named by the owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: String,
    pub effort: Option<String>,
}

/// Who paused a team, which says who may let it go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PauseOrigin {
    Owner,
    /// A person stopped the parent.
    Stop,
    Agent,
    Restart,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub enabled: bool,
    pub paused: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub paused_by: Option<PauseOrigin>,
    #[serde(default, skip_serializing_if = "none")]
    pub paused_at: Option<Time>,
    pub profiles: Vec<Profile>,
    /// `false` leaves only the model of the parent and the profiles.
    #[serde(default, skip_serializing_if = "none")]
    pub any_model: Option<bool>,
}

impl Default for Config {
    fn default() -> Self {
        let any_model = Some(true);
        Self { enabled: true, paused: false, paused_by: None, paused_at: None, profiles: vec![], any_model }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub root_thread_id: ThreadId,
    pub settlement: Settlement,
    pub config: Config,
    pub agents: Vec<Child>,
    /// Those that the agent of the conversation started by itself.
    pub native_agents: Vec<Native>,
    /// The latest letters, oldest first.
    pub messages: Vec<Letter>,
    pub turns_used: u32,
    pub usage: Usage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Settlement {
    WaitingForChildren,
    ResultAvailable,
    NeedsInput,
    Settled,
}

/// A machine of the group, by its core and by what its owner calls it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub core_id: String,
    pub name: String,
}

methods! {
    Get = "delegation.get" (ThreadParams) -> Team, DEVICE | AGENT;
    Configure = "delegation.configure" (ConfigureParams) -> Team, OWNER;
    /// Gives work to a new child, which starts at once.
    Spawn = "delegation.spawn" (SpawnParams) -> Child, AGENT;
    ListModels = "delegation.models" (ModelsParams) -> Models, AGENT;
    Send = "delegation.send" (SendParams) -> Letter, DEVICE | AGENT;
    /// Stops a child, or all of them and pauses the team.
    StopTeam = "delegation.stop" (MemberParams) -> StoppedTeam, DEVICE | AGENT;
    /// Lifts a pause, and has the children that were stopped go on.
    ResumeTeam = "delegation.resume" (MemberParams) -> Resumed, AGENT;
    /// A page of what a turn of a child answered.
    ReadResult = "delegation.result" (ResultParams) -> ResultPage, DEVICE | AGENT;
    /// Answers once a child has something to say, or none is at work.
    Wait = "delegation.wait" (WaitParams) -> Waited, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureParams {
    pub thread_id: ThreadId,
    pub config: Config,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnParams {
    pub thread_id: ThreadId,
    pub task: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub profile_id: Option<String>,
    /// `provider/model`, or enough of a name to know it by.
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub speed: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Asked>,
    /// A worktree of its own, from the last commit of the parent.
    #[serde(default)]
    pub worktree: bool,
    /// Another machine of the group, by its name or its core.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
    /// The one to work in there, when it is not named like that of the parent.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
    /// Asks the agents again, instead of what they said last.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Models {
    pub any_model: bool,
    pub choices: Vec<ModelChoice>,
    /// Those that their agent no longer offers and still runs. The core alone knows them.
    #[serde(skip)]
    pub older: Vec<ModelChoice>,
    pub unavailable: Vec<Unavailable>,
}

impl Models {
    /// Everything that a full name finds.
    pub fn all(&self) -> impl Iterator<Item = &ModelChoice> {
        self.choices.iter().chain(&self.older)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub provider_id: String,
    pub provider_name: String,
    pub account_id: AccountId,
    pub model: String,
    pub name: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    #[serde(default)]
    pub speeds: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<Alias>,
    /// What it reads beside text and pictures: `audio`, `video`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<String>,
    /// The one of the conversation that asks.
    pub current: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unavailable {
    pub provider_id: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendParams {
    pub thread_id: ThreadId,
    pub to_thread_id: ThreadId,
    pub text: String,
    pub request_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberParams {
    pub thread_id: ThreadId,
    /// One child. All of them without it.
    #[serde(default, skip_serializing_if = "none")]
    pub agent_id: Option<ThreadId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct StoppedTeam {
    pub stopped: u32,
    /// How many stops another machine was not told of yet.
    #[serde(default, skip_serializing_if = "none")]
    pub pending: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Resumed {
    pub unpaused: bool,
    pub agents: Vec<ThreadId>,
    /// The workflows that go on.
    pub runs: Vec<RunId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultParams {
    pub thread_id: ThreadId,
    pub agent_id: ThreadId,
    pub turn_id: TurnId,
    #[serde(default, skip_serializing_if = "none")]
    pub offset: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultPage {
    pub result_ref: ResultRef,
    pub text: String,
    /// In characters, as a client counts them.
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub agent_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waited {
    pub state: Settlement,
    pub timed_out: bool,
    pub agents: Vec<Child>,
}

events! {
    Changed = "delegation.changed", |event| Watchers(event.thread_id), DEVICE | AGENT;
}

/// Something of a team did, whatever it is: its children, its letters or its settings.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
}
