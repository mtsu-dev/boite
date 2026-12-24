//! The row of a conversation, and what it says of the work in it.

use super::{BackgroundWait, BackgroundWork};
use crate::{
    AccountId, CouncilId, MessageId, MochiSessionId, ProjectId, ThreadId, Time, TurnId,
    activity::Controls,
    branches::ForkOrigin,
    context::ContextMode,
    is_false,
    moves::{MachineMove, Notice, PendingMove},
    none,
    plugins::Actor,
    pulls::PullRequestWatch,
    team::Machine,
    turns::{Recovery, Retry},
    worktrees::{FolderGone, Start, WorktreeRemoved},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ArchiveReason {
    Plugin {
        archived_at: Time,
        #[serde(flatten)]
        by: Actor,
    },
}

/// A row of the sidebar. The journal keeps it as the JSON clients receive, so a list is read without being decoded.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: ThreadId,
    pub project_id: Option<ProjectId>,
    /// The conversation that started this one, for a subagent.
    #[serde(default, skip_serializing_if = "none")]
    pub parent_thread_id: Option<ThreadId>,
    /// It is the conversation of a [mochi](crate::mochis).
    #[serde(default, skip_serializing_if = "none")]
    pub agent_session_id: Option<MochiSessionId>,
    /// The council whose salon this is: no agent works in it.
    #[serde(default, skip_serializing_if = "none")]
    pub council_id: Option<CouncilId>,
    #[serde(default, skip_serializing_if = "none")]
    pub fork_origin: Option<ForkOrigin>,
    pub title: String,
    pub title_source: TitleSource,
    /// Absent until something was said.
    #[serde(default, skip_serializing_if = "none")]
    pub title_state: Option<TitleState>,

    // What it runs on.
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(default)]
    pub speed: Option<String>,
    pub permission_mode: PermissionMode,
    /// What it starts with, when that is not everything.
    #[serde(default, skip_serializing_if = "none")]
    pub context_mode: Option<ContextMode>,
    pub cwd: String,
    pub branch: Option<String>,
    /// The core made its name up, until there is something to name it after.
    #[serde(default)]
    pub branch_naming_pending: bool,
    #[serde(default)]
    pub worktree_start: Option<Start>,
    #[serde(default)]
    pub worktree_removed: Option<WorktreeRemoved>,
    #[serde(default)]
    pub folder_gone: Option<FolderGone>,
    /// Counts changes of account, model, effort or speed, so a client can say which choice it saw.
    #[serde(default)]
    pub selection_version: u64,

    /// The provider's own conversation, for the next prompt to continue it.
    pub session_id: Option<String>,
    /// Counts them: an agent at work in an older one has no more say.
    #[serde(default)]
    pub session_generation: u64,
    /// Where in it to go on from, when the end of it was taken back.
    #[serde(default, skip_serializing_if = "none")]
    pub session_resume_at: Option<String>,

    pub status: ThreadStatus,
    #[serde(default)]
    pub running_since: Option<Time>,
    /// When what goes on now was asked for. The turns that Boite adds to carry it on do not change it.
    #[serde(default)]
    pub request_since: Option<Time>,
    /// For how many milliseconds the turn that runs stood on a person, until `waiting_since`.
    #[serde(default)]
    pub waited: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub waiting_since: Option<Time>,
    #[serde(default)]
    pub context: Option<Context>,
    #[serde(default)]
    pub prompt_cache: Option<PromptCache>,
    #[serde(default)]
    pub open_questions: u32,
    pub unread: bool,
    /// The first answer that came while nobody watched, where whoever opens it begins to read.
    #[serde(default, skip_serializing_if = "none")]
    pub first_unread_message_id: Option<MessageId>,
    pub archived: bool,
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub done_at: Option<Time>,
    /// Its agent wants it in Done, which waits for the user to read the answer.
    #[serde(default)]
    pub agent_done_at: Option<Time>,
    #[serde(default)]
    pub archived_at: Option<Time>,
    /// Who put it away, when it was no person.
    #[serde(default, skip_serializing_if = "none")]
    pub archive_reason: Option<ArchiveReason>,
    /// The plugin that made it.
    #[serde(default, skip_serializing_if = "none")]
    pub created_by: Option<Actor>,
    /// Off the lists until then.
    #[serde(default)]
    pub snoozed_until: Option<Time>,
    /// When its agent asked to be woken.
    #[serde(default)]
    pub wake: Option<Wake>,
    /// What the core will try again by itself.
    #[serde(default)]
    pub retry: Option<Retry>,
    /// The last turn, when it was cut and can go on.
    #[serde(default)]
    pub recovery: Option<Recovery>,
    /// What its agent left running.
    #[serde(default)]
    pub background_work: Option<BackgroundWork>,
    /// The pull requests that will wake its agent.
    #[serde(default)]
    pub pull_request_watches: Vec<PullRequestWatch>,
    /// It leaves nothing behind once it is over, and no list shows it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub incognito: bool,
    /// The conversation it works for is: it leaves with that one, and no notification or search tells of it.
    #[serde(default)]
    pub incognito_parent: bool,
    /// The conversation it works for is that of a mochi, whose sidebar shows the work of its subagents by project.
    #[serde(default, skip_serializing_if = "is_false")]
    pub parent_is_bot: bool,
    #[serde(default)]
    pub activity_controls: Option<Controls>,
    /// A subagent has answered, and what it left running is to wake it. Or was.
    #[serde(default)]
    pub background_wait: Option<BackgroundWait>,
    /// The last of its interruptions that a person was told of and put away.
    #[serde(default)]
    pub interruption_read_at: Option<Time>,
    /// Its subagents that asked something nobody answered yet.
    #[serde(default)]
    pub subagent_questions: Vec<Asking>,
    /// Its subagents that work or ask on another machine, whose rows no client of this one has.
    #[serde(default)]
    pub remote_subagents: Option<Working>,
    /// How far it is on its way to another machine. Once it left, nothing is said here any more.
    #[serde(default)]
    pub machine_move: Option<MachineMove>,
    /// Where it goes once its turn is over.
    #[serde(default)]
    pub pending_move: Option<PendingMove>,
    /// It works somewhere else than its agent knows, who is told with the next prompt.
    #[serde(default)]
    pub move_note: Option<Notice>,
    #[serde(default)]
    pub last_user_message_at: Option<Time>,
    pub created_at: Time,
    pub updated_at: Time,

    // Known only while it runs: the core adds them on the way out and never stores them.
    #[serde(default, skip_serializing_if = "none")]
    pub load: Option<Load>,
    #[serde(default, skip_serializing_if = "none")]
    pub progress: Option<Progress>,
}

impl Thread {
    /// Whether what is said in it stays in it: no notification and no search tells of it.
    pub fn is_private(&self) -> bool {
        self.incognito || self.incognito_parent
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThreadStatus {
    Idle,
    Queued,
    Running,
    /// On a person: a permission or a question.
    Waiting,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TitleSource {
    Prompt,
    Agent,
    User,
}

/// How often a conversation was named, and whether its name is a guess or yet to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleState {
    pub version: u32,
    pub needs_refinement: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    #[default]
    Default,
    AcceptEdits,
    BypassPermissions,
    Yolo,
    Plan,
    DontAsk,
}

/// How full the model's window is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub tokens: u64,
    pub window: Option<u64>,
    pub at: Time,
    /// The agent made its conversation shorter and has not said what is left. `tokens` is then 0 and says nothing.
    #[serde(default, skip_serializing_if = "none")]
    pub pending: Option<bool>,
    /// What there was before that. An agent that says as much again may only repeat itself.
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<u64>,
    /// What the conversation had used by then, as the agent counts it. A reading with the same count is an old one.
    #[serde(default, skip_serializing_if = "none")]
    pub billed: Option<u64>,
    /// What `tokens` is made of, from an agent that says so. A conversation whose cache is cold costs more to go on with.
    #[serde(default, skip_serializing_if = "none")]
    pub breakdown: Option<Breakdown>,
}

/// The last request of an agent: what it read anew, what it had read before, and what it wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakdown {
    pub input: u64,
    pub cache: u64,
    pub output: u64,
}

/// How long the provider of an agent keeps what it was told. A prompt that comes in time is read from there, for a
/// tenth of the price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptCache {
    /// When it was last used, which each use starts again.
    pub at: Time,
    pub ttl_seconds: u32,
    /// The provider may keep it until then, and does not promise it.
    #[serde(default, skip_serializing_if = "none")]
    pub max_seconds: Option<u32>,
    pub source: CacheSource,
    /// What the last turn read from it.
    pub read_tokens: u64,
    /// Another model or another account has none of it.
    pub model: Option<String>,
    pub account_id: AccountId,
}

/// Who says how long it is kept: the agent, or what its provider publishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheSource {
    Reported,
    Documented,
}

/// What the processes of a conversation use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Load {
    pub processes: u32,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
}

/// What the agent is doing right now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub turn_id: TurnId,
    pub phase: Phase,
    pub detail: Option<String>,
    /// When something of it last showed.
    pub at: Time,
    pub since: Time,
    /// When its provider was last heard, though it may not have gone on since.
    #[serde(default, skip_serializing_if = "none")]
    pub provider_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Starting,
    Thinking,
    Compacting,
    Retrying,
    Tool,
    Working,
    Waiting,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asking {
    pub thread_id: ThreadId,
    pub title: String,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<Machine>,
}

/// Several subagents in short.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Working {
    pub count: u32,
    /// When the first of them began.
    pub since: Option<Time>,
    /// How many wait for a person.
    pub asking: u32,
    /// How many of `count` can do nothing before a person answers.
    #[serde(default)]
    pub blocked: u32,
    /// How many of `count` have only the checks of a pull request to wait for.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub watching: u32,
    /// How many of `count` have a known start, and the sum of those: `timed * now - start_sum` is how long they have
    /// worked together.
    #[serde(default)]
    pub timed: u32,
    #[serde(default)]
    pub start_sum: i64,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// A turn the agent asked for, at a moment it chose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wake {
    pub at: Time,
    pub prompt: String,
    pub reason: Option<String>,
    /// The turn that asked.
    pub turn_id: TurnId,
}
