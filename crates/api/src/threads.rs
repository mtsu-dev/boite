//! Conversations: the rows of the sidebar, and one of them opened.

mod background;
mod opened;
mod row;
mod shape;

pub use background::*;
pub use opened::*;
pub use row::*;
pub use shape::*;

use crate::{
    AccountId,
    Audience::{Everyone, Watchers},
    DEVICE, Done, Json, OWNER, ProjectId, ThreadId, Time,
    call::{events, methods},
    context::Asked,
    messages::Channels,
    none,
    rules::{SomeId, given, here},
    turns::Turn,
};
use serde::{Deserialize, Serialize};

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
    /// The instructions and the tools that its agent was last asked with.
    GetShape = "threads.agentShape" (ThreadParams) -> AgentShape, OWNER;
    Subscribe = "threads.subscribe" (SubscribeParams) -> Done, DEVICE;
    Unsubscribe = "threads.unsubscribe" (ThreadParams) -> Done, DEVICE;
    /// What its agent read of other people is fine: it goes on, with all the tools it had.
    TrustContactHistory = "threads.trustContactHistory" (ThreadParams) -> Done, OWNER;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadParams {
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeParams {
    pub thread_id: ThreadId,
    /// What the client hears of the messages that are written there. Without it, everything.
    #[serde(default, skip_serializing_if = "none")]
    pub channels: Option<Channels>,
}

/// Of one conversation, or of all.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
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
    #[serde(default, skip_serializing_if = "none", deserialize_with = "here")]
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
    pub run: SomeId,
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
    /// What this connection had [prepared](crate::composer::Prepare) for it, under a name of its own.
    #[serde(default, skip_serializing_if = "none")]
    pub preparation_id: Option<String>,
    /// A client that lost the answer asks again under the same id, and gets the conversation that it made.
    #[serde(default, skip_serializing_if = "none")]
    pub client_request_id: Option<String>,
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
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub model: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub effort: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub speed: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub permission_mode: Option<PermissionMode>,
    /// Refuses to move to an account that would have to be told the whole conversation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_saved_session: bool,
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
    /// In a new worktree of the project.
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Asked>,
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
    /// `null` brings it back now.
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
