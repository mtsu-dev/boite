//! Teams: a conversation, and the subagents its agent gave work to.

use crate::{
    AGENT, AccountId,
    Audience::Watchers,
    DEVICE, Json, OWNER, RunId, ThreadId, Time, TurnId,
    call::{events, methods},
    context::Asked,
    letters::Letter,
    none,
    providers::Choice,
    threads::Thread,
    turns::{Turn, Usage},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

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
    pub native_agents: Vec<()>,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Child {
    pub thread: Json<Thread>,
    pub profile_id: String,
    pub task: String,
    pub last_turn: Option<Turn>,
    /// The start of what its last turn answered.
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub result_ref: Option<ResultRef>,
    #[serde(default, skip_serializing_if = "none")]
    pub settlement: Option<Settlement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs_input: Vec<Need>,
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<OwnFolder>,
    /// Where it works, when that is another machine of the group.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<Machine>,
}

/// A machine of the group, by its core and by what its owner calls it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub core_id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultRef {
    pub agent_id: ThreadId,
    pub turn_id: TurnId,
}

/// What a child waits for somebody to say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Need {
    Question { id: String, text: String, options: Vec<String>, allow_text: bool, multiple: bool, blocking: bool },
    Permission { id: String, tool_name: String, description: Option<String> },
}

/// What an answer to a question looks like.
pub fn answer_form(options: bool, allow_text: bool, multiple: bool) -> String {
    let labels = if multiple { "one or more option labels separated by commas" } else { "one option label" };
    let words = if allow_text { ", or free text" } else { "" };
    if options { format!("{labels} as written{words}") } else { "free text".into() }
}

impl Need {
    /// The name of what was asked.
    pub fn id(&self) -> &str {
        match self {
            Self::Question { id, .. } | Self::Permission { id, .. } => id,
        }
    }

    /// How `boite` shows what a child waits for.
    pub fn line(&self, child: ThreadId) -> String {
        match self {
            Self::Permission { tool_name, description, .. } => {
                let about = description.as_deref().map(|about| format!(" ({})", clip(about, 160))).unwrap_or_default();
                format!(
                    "  needs the user's approval: {tool_name}{about}; only the user can approve it, in its conversation"
                )
            }
            Self::Question { text, options, blocking, .. } => {
                let blocked = if *blocking { " (blocked)" } else { "" };
                let options = options.iter().map(|label| json!(label).to_string()).collect::<Vec<_>>().join(" | ");
                let options = if options.is_empty() { options } else { clip(&format!(" options: {options}"), 300) };
                let text = json!(clip(text, 300));
                format!("  asks{blocked}: {text}{options}; answer: boite send {child} \"<answer>\"")
            }
        }
    }
}

/// The start of a text, on one line.
fn clip(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// The worktree of a child.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnFolder {
    pub branch: String,
    pub path: String,
    /// The commit it was made from.
    pub base: Option<String>,
    pub state: FolderState,
    /// How many commits it has beyond that one.
    #[serde(default, skip_serializing_if = "none")]
    pub commits: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub dirty: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

impl OwnFolder {
    /// Where the work of a child is: the branch to merge, or that nothing was left to merge.
    pub fn line(&self) -> String {
        let Self { branch, path, .. } = self;
        let base = self.base.as_ref().map_or("its base", |base| base.get(..12).unwrap_or(base));
        let error = self.error.as_ref().map(|error| format!(" ({error})")).unwrap_or_default();
        let commits = self.commits.unwrap_or_default();
        match self.state {
            FolderState::Pending => {
                format!("Worktree: {path} on branch {branch}, made from your HEAD when its first turn starts{error}.")
            }
            FolderState::Active => format!("Worktree: {path} on branch {branch}, in use{error}."),
            FolderState::Removed if commits > 0 => format!(
                "Worktree: removed with its branch {branch}, whose commits were merged or are on another branch."
            ),
            FolderState::Removed => {
                format!("Worktree: removed with its branch {branch}, no commit and no change beyond {base}.")
            }
            FolderState::Kept => {
                let plural = if commits == 1 { "" } else { "s" };
                let (dirty, then, last) = if self.dirty == Some(true) {
                    (" and uncommitted changes", " once its changes are committed", "")
                } else {
                    ("", "", " Once this subagent is done, Boite removes the folder and keeps the branch.")
                };
                format!(
                    "Worktree kept: {path} on branch {branch}, {commits} commit{plural} beyond {base}{dirty}{error}. \
                     Merge it with git merge {branch}{then}.{last}"
                )
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderState {
    /// It is made as the first turn starts.
    Pending,
    Active,
    Kept,
    Removed,
}

methods! {
    Get = "delegation.get" (GetParams) -> Team, DEVICE | AGENT;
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

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    pub thread_id: ThreadId,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<Choice>,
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
