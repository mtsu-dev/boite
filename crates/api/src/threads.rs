//! Conversations: the rows of the sidebar, and one of them opened.

use crate::{
    AccountId,
    Audience::{Everyone, Watchers},
    CouncilId, DEVICE, Done, Json, MessageId, MochiSessionId, OWNER, ProjectId, ThreadId, Time, TurnId,
    activity::{Activity, Controls, Suggestion},
    branches::ForkOrigin,
    call::{events, methods},
    context::{Asked, ContextMode},
    json::split,
    messages::Message,
    moves::{MachineMove, Notice, PendingMove},
    none,
    permissions::Permission,
    pulls::PullRequestWatch,
    questions::Question,
    team::Machine,
    turns::{Recovery, Retry, Turn},
    worktrees::{FolderGone, Start, WorktreeRemoved},
};
use serde::{Deserialize, Deserializer, Serialize};
use std::ops::Not;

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
    #[serde(default)]
    pub context: Option<Context>,
    #[serde(default)]
    pub open_questions: u32,
    pub unread: bool,
    pub archived: bool,
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub done_at: Option<Time>,
    /// Its agent wants it in Done, which waits for the user to read the answer.
    #[serde(default)]
    pub agent_done_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub archived_at: Option<Time>,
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
    #[serde(default, skip_serializing_if = "Not::not")]
    pub incognito: bool,
    /// The conversation it works for is: it leaves with that one, and no notification or search tells of it.
    #[serde(default)]
    pub incognito_parent: bool,
    #[serde(default)]
    pub activity_controls: Option<Controls>,
    /// A subagent has answered, and what it left running is to wake it. Or was.
    #[serde(default)]
    pub background_wait: Option<BackgroundWait>,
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub tokens: u64,
    pub window: Option<u64>,
    pub at: Time,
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
    pub at: Time,
    pub since: Time,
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

/// Something the agent left running, which outlives its turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTask {
    pub id: String,
    pub kind: BackgroundKind,
    pub description: String,
    /// The call that started it.
    pub tool_id: Option<String>,
    pub started_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundKind {
    Shell,
    Agent,
    Monitor,
    Workflow,
    Other,
}

/// What a row says of all that runs in the background.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BackgroundWork {
    pub kinds: Vec<BackgroundKind>,
    pub since: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum BackgroundWait {
    Waiting { r#for: String, since: Time, until: Option<Time> },
    Interrupted { r#for: String, reason: Interruption, at: Time },
}

/// How work ended without waking the agent that had left it running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Interruption {
    Cancelled,
    NoLongerReported,
    SessionEnded,
    CoreRestarted,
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
pub struct Working {
    pub count: u32,
    /// When the first of them began.
    pub since: Option<Time>,
    /// How many wait for a person.
    pub asking: u32,
}

/// One of them as it was last seen, running or not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundRecord {
    #[serde(flatten)]
    pub task: BackgroundTask,
    pub thread_id: ThreadId,
    pub provider_id: String,
    pub session_generation: u64,
    /// The turn that started it.
    pub parent_turn_id: Option<TurnId>,
    pub state: BackgroundState,
    pub observed_at: Time,
    pub finished_at: Option<Time>,
    pub reason: Option<BackgroundEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundState {
    Running,
    /// Its agent no longer tells of it, and did not say how it went.
    Ended,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackgroundEnd {
    NoLongerReported,
    SessionEnded,
    CoreRestarted,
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

/// A line of the agent's own to-do list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub text: String,
    pub status: TaskStatus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
}

/// A slash command the agent offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    pub description: Option<String>,
    pub hint: Option<String>,
}

methods! {
    List = "threads.list" (ListParams) -> Json<Vec<Thread>>, DEVICE;
    /// The sidebar, whole or since a cursor.
    ListChanges = "threads.listChanges" (ChangesParams) -> Changes, DEVICE;
    /// One conversation with its latest messages. Once a client opened it, it hears its events.
    Get = "threads.get" (GetParams) -> Json<Snapshot>, DEVICE;
    Create = "threads.create" (CreateParams) -> Json<Thread>, DEVICE;
    Update = "threads.update" (UpdateParams) -> Json<Thread>, DEVICE;
    PreviewAccountSwitch = "threads.previewAccountSwitch" (SwitchParams) -> Switch, DEVICE;
    Archive = "threads.archive" (ArchiveParams) -> Json<Thread>, DEVICE;
    Pin = "threads.pin" (PinParams) -> Json<Thread>, DEVICE;
    Remove = "threads.remove" (ThreadParams) -> Done, DEVICE;
    MarkRead = "threads.markRead" (MarkReadParams) -> Done, DEVICE;
    /// Off the lists until a moment, or back at once with `null`.
    Snooze = "threads.snooze" (SnoozeParams) -> Json<Thread>, DEVICE;
    /// Has the agent summarise the conversation to free its window: a turn like another.
    Compact = "threads.compact" (CompactParams) -> Turn, DEVICE;
    /// Names it again after its first prompt.
    Retitle = "threads.retitle" (ThreadParams) -> Json<Thread>, DEVICE;
    Stats = "threads.stats" (ThreadParams) -> StatsAnswer, DEVICE;
    /// A conversation and its first prompt, for a command line that knows a project and little else.
    CreateFromPrompt = "threads.createFromPrompt" (FromPromptParams) -> FromPrompt, OWNER;
    Subscribe = "threads.subscribe" (ThreadParams) -> Done, DEVICE;
    Unsubscribe = "threads.unsubscribe" (ThreadParams) -> Done, DEVICE;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadParams {
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    #[serde(default, skip_serializing_if = "none")]
    pub project_id: Option<ProjectId>,
    #[serde(default)]
    pub include_archived: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChangesParams {
    #[serde(default, skip_serializing_if = "none")]
    pub since: Option<Cursor>,
    /// For a client that reads a long list in pages.
    #[serde(default, skip_serializing_if = "none")]
    pub page: Option<ListPage>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ListPage {
    /// The first one, always `true`.
    First(bool),
    /// What the page before gave as its `next`.
    Next(String),
}

/// A place in the history of the list. It is worth something only with the journal that gave it: `run` names that one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    pub run: String,
    pub seq: u64,
}

/// Every row of the list, or what moved in it since a cursor.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changes {
    pub kind: ChangesKind,
    pub cursor: Cursor,
    pub threads: Json<Vec<Thread>>,
    /// Those that left the list, unless this is all of it.
    #[serde(default, skip_serializing_if = "none")]
    pub removed: Option<Vec<ThreadId>>,
    /// Asks for the page after this one, when there is more.
    #[serde(default, skip_serializing_if = "none")]
    pub next: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangesKind {
    Full,
    Changes,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    pub thread_id: ThreadId,
    /// The message that a person was reading. Without it, the page is the last one.
    #[serde(default, skip_serializing_if = "none")]
    pub around: Option<MessageId>,
    /// How many messages at most.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_bytes: Option<usize>,
    /// Present when a person opens it, rather than a client that only looks.
    #[serde(default, skip_serializing_if = "none")]
    pub open: Option<Open>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    /// The conversation it replaces on screen, whose events stop.
    #[serde(default, skip_serializing_if = "none")]
    pub previous: Option<ThreadId>,
    #[serde(default)]
    pub mark_read: bool,
}

/// A conversation as a client opens it: its row, and what it shows.
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    #[serde(flatten)]
    pub thread: Thread,
    #[serde(flatten)]
    pub shown: Shown,
}

impl<'de> Deserialize<'de> for Snapshot {
    fn deserialize<D: Deserializer<'de>>(text: D) -> Result<Self, D::Error> {
        split(text).map(|(thread, shown)| Self { thread, shown })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub messages: Vec<Json<Message>>,
    /// Where the page before this one ends, `null` when these are the first messages.
    pub messages_before: Option<MessageId>,
    /// Where the page after this one starts, unless these are the last messages.
    #[serde(default, skip_serializing_if = "none")]
    pub messages_after: Option<MessageId>,
    /// How many messages come before these.
    #[serde(default)]
    pub message_offset: usize,
    pub turns: Vec<Turn>,
    pub commands: Vec<Command>,
    #[serde(default)]
    pub background: Vec<BackgroundTask>,
    #[serde(default)]
    pub background_history: Vec<BackgroundRecord>,
    #[serde(default)]
    pub activity: Activity,
    #[serde(default)]
    pub suggestion: Option<Suggestion>,
    /// Only for a client that [opens](GetParams::open) it, which takes this for its subscription.
    #[serde(default, skip_serializing_if = "none")]
    pub opened: Option<Opened>,
}

/// What waits on a person in the conversation.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Opened {
    pub permissions: Vec<Permission>,
    pub questions: Vec<Question>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateParams {
    pub project_id: ProjectId,
    pub provider_id: String,
    pub account_id: AccountId,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub cwd: Option<String>,
    /// Works in a new worktree of the project, on a branch of its own.
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<NewWorktree>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub speed: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub permission_mode: Option<PermissionMode>,
    /// Only in the drafts, in a folder the core makes for it.
    #[serde(default)]
    pub incognito: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Asked>,
    /// The caller hears its events at once, without opening it.
    #[serde(default)]
    pub subscribe: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NewWorktree {
    /// Named by the core when absent.
    #[serde(default, skip_serializing_if = "none")]
    pub branch: Option<String>,
}

/// What to change. An absent field stays as it is, a `null` one goes back to the provider's default.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub account_id: Option<AccountId>,
    /// The choices the person had on screen. The change is refused when they are no longer the current ones.
    #[serde(default, skip_serializing_if = "none")]
    pub expected_selection_version: Option<u64>,
    #[serde(default, skip_serializing_if = "none", with = "given")]
    pub model: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", with = "given")]
    pub effort: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", with = "given")]
    pub speed: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub permission_mode: Option<PermissionMode>,
}

/// Tells a field that is `null` from one that is absent.
pub(crate) mod given {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, T: Serialize>(value: &Option<Option<T>>, to: S) -> Result<S::Ok, S::Error> {
        value.as_ref().unwrap_or(&None).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<Option<T>>, D::Error> {
        Option::deserialize(from).map(Some)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveParams {
    pub thread_id: ThreadId,
    /// Absent archives it; `false` brings it back.
    #[serde(default, skip_serializing_if = "none")]
    pub archived: Option<bool>,
    /// Marks it done, and refuses while something still works in it.
    #[serde(default)]
    pub only_if_idle: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkReadParams {
    pub thread_id: ThreadId,
    /// Only the interruption of that moment was seen, not the messages.
    #[serde(default, skip_serializing_if = "none")]
    pub interruption_at: Option<Time>,
}

/// What the whole conversation holds, past the pages a client has.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsAnswer {
    pub thread_id: ThreadId,
    pub compactions: u32,
    pub prompts: u32,
}

/// What is left out is as in the last conversation of the project.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FromPromptParams {
    /// Its id, its name or its folder.
    pub project: String,
    pub prompt: String,
    pub client_request_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub source_thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub speed: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FromPrompt {
    pub thread: Json<Thread>,
    pub turn: Turn,
    /// The name of the project.
    pub project: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub pinned: Option<bool>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnoozeParams {
    pub thread_id: ThreadId,
    pub until: Option<Time>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_selection_version: Option<u64>,
}

events! {
    Updated = "thread.updated", |_| Everyone, DEVICE;
    Created = "thread.created", |_| Everyone, DEVICE;
    Removed = "thread.removed", |_| Everyone, DEVICE;
    LoadChanged = "thread.load", |_| Everyone, DEVICE;
    ProgressChanged = "thread.progress", |_| Everyone, DEVICE;
    CommandsChanged = "thread.commands", |event| Watchers(event.thread_id), DEVICE;
    BackgroundChanged = "thread.background", |event| Watchers(event.thread_id), DEVICE;
}

/// A row changed. It carries the row as written, so that it is serialised once for the journal and the clients.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Json<Thread>);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Created(pub Json<Thread>);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    pub thread_id: ThreadId,
    /// Whether it can come back.
    #[serde(default, skip_serializing_if = "none")]
    pub undoable: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadChanged {
    pub thread_id: ThreadId,
    pub load: Load,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressChanged {
    pub thread_id: ThreadId,
    pub progress: Progress,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandsChanged {
    pub thread_id: ThreadId,
    pub commands: Vec<Command>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundChanged {
    pub thread_id: ThreadId,
    pub tasks: Vec<BackgroundTask>,
    pub history: Vec<BackgroundRecord>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchParams {
    pub thread_id: ThreadId,
    pub account_id: AccountId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Switch {
    pub session: AfterSwitch,
}

/// What becomes of the memory of an agent when its conversation changes accounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AfterSwitch {
    Unchanged,
    /// The other account knows the conversation too.
    Resume,
    /// It is told what was said, and starts anew.
    Fresh,
}
