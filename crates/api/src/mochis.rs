//! Mochis: agents with a name, a memory and habits, each in one conversation that never ends.
//!
//! What one does regularly is in [`routines`](crate::routines), what it keeps in files in
//! [`notebooks`](crate::notebooks).

use crate::{
    AGENT, AccountId,
    Audience::Everyone,
    DEVICE, MochiId, MochiSessionId, OWNER, ProjectId, QuestionId, RoutineId, ThreadId, Time, TurnId,
    call::{events, methods},
    none,
    routines::Routine,
    rules::given,
    settings::SettingAsk,
    team,
    threads::PermissionMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Who it is, in the words of its person.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: MochiId,
    /// Counts its changes: whoever saves one says which it saw.
    pub revision: u64,
    pub created_at: Time,
    pub updated_at: Time,
    #[serde(flatten)]
    pub own: Draft,
}

/// A project that a mochi looks after.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProjectOf {
    Here(ProjectId),
    /// `<machine>/<project>`, of another machine of the group.
    There(String),
}

/// All of a profile that its person writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub name: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub instructions: String,
    /// A robot drawn from a few numbers, or an imported picture: `img:` and 16 digits.
    #[serde(default)]
    pub avatar: String,
    pub selection: Selection,
    pub status: Standing,
    #[serde(default, skip_serializing_if = "none")]
    pub project_ids: Option<Vec<ProjectOf>>,
    #[serde(default, skip_serializing_if = "none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub notify: Option<Notify>,
    /// It starts a turn at least this often.
    #[serde(default, skip_serializing_if = "none")]
    pub watch_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub rights: Option<Rights>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: PermissionMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Active,
    /// It answers, and no longer wakes by itself.
    Paused,
    Archived,
}

/// When its person hears of a turn it began by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Notify {
    #[default]
    WhenNeeded,
    EachStep,
    MorningOnly,
}

/// What it does alone, what it asks before, and what it never does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rights {
    pub alone: Vec<String>,
    pub ask: Vec<String>,
    pub never: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: MochiSessionId,
    pub revision: u64,
    pub created_at: Time,
    pub updated_at: Time,
    pub agent_id: MochiId,
    pub thread_id: ThreadId,
}

/// What it may run on and what it does by itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub default_route: Selection,
    pub allowed_routes: Vec<team::Profile>,
    pub subagents: team::Config,
    /// It goes over what was said and keeps what matters.
    #[serde(default, skip_serializing_if = "none")]
    pub auto_memory: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub nightly_tidy: Option<bool>,
    /// What happens in its projects wakes it, instead of waiting for its next routine.
    #[serde(default, skip_serializing_if = "none")]
    pub event_wakes: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub add_projects: Option<bool>,
    #[serde(default)]
    pub daily_budget_usd: Option<f64>,
}

/// Which mochis may use an account: all of them when it does not say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub account_id: AccountId,
    pub agent_ids: Option<Vec<MochiId>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: u64,
    pub profiles: Vec<Profile>,
    pub sessions: Vec<Session>,
    pub routines: Vec<Routine>,
    pub status: Vec<Status>,
    pub watches: Vec<Watch>,
    pub account_grants: Vec<Grant>,
    pub limits: Limits,
    pub entrusted: Vec<Entrusted>,
    pub brain_root: Root,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// None of them wakes by itself.
    pub paused: bool,
}

/// The folder that holds theirs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    pub path: String,
    pub custom: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub agent_id: MochiId,
    pub thread_id: Option<ThreadId>,
    pub state: State,
    /// What its turn is doing, in a few words.
    pub activity: Option<String>,
    /// Why it cannot run, in a sentence that says what to do.
    pub problem: Option<String>,
    pub next_wake: Option<NextWake>,
    pub unread: u32,
    pub last: Option<Said>,
    pub today: Today,
    pub memory: Option<Pass>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<Apart>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Working,
    Queued,
    Waiting,
    Idle,
    Paused,
    Archived,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextWake {
    pub at: Time,
    pub routine_id: RoutineId,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    pub at: Time,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Today {
    pub turns: u32,
    /// Those that no person began.
    pub wakes: u32,
    pub quiet: u32,
    pub cost_usd: f64,
}

/// Its last look back at what was said.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    pub thread_id: ThreadId,
    pub status: PassStatus,
    pub summary: Option<String>,
    pub at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PassStatus {
    Running,
    Done,
    Unchanged,
    Error,
}

/// A routine that runs in a conversation of its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Apart {
    pub thread_id: ThreadId,
    pub routine_id: RoutineId,
    pub started_at: Time,
}

/// A conversation on its desk.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub agent_id: MochiId,
    pub thread_id: ThreadId,
    pub title: String,
    pub project_id: Option<ProjectId>,
    pub origin: Origin,
    pub since: Time,
    pub created_at: Time,
    pub state: WatchState,
    pub stalled_since: Option<Time>,
    pub last_activity_at: Time,
    pub pull_request: Option<WatchedPull>,
    pub question: Option<WatchedQuestion>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// It only wrote to it.
    Touched,
    Followed,
    Entrusted,
    Started,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WatchState {
    Working,
    Queued,
    NeedsYou,
    Failed,
    Idle,
    Done,
    Archived,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchedPull {
    pub number: u64,
    pub url: String,
    pub state: PullState,
    pub checks: Option<Checks>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PullState {
    Draft,
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checks {
    Pending,
    Passing,
    Failing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchedQuestion {
    pub id: QuestionId,
    pub text: String,
    pub options: Vec<String>,
}

/// A conversation that a person gave it to bring to its end.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entrusted {
    pub thread_id: ThreadId,
    pub agent_id: MochiId,
    pub objective: String,
    pub at: Time,
}

/// Its folder, and the two files that every session of its agent begins with.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Brain {
    pub path: String,
    pub instructions: String,
    pub memory: String,
    pub revision: String,
}

events! {
    /// Something about a mochi is no longer what it was: whoever shows them asks again.
    Changed = "agents.changed", |_| Everyone, DEVICE;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Changed {
    pub revision: u64,
}

methods! {
    /// All of them, or only the one that asks.
    Get = "agents.snapshot" (GetParams) -> Snapshot, DEVICE | AGENT;
    Save = "agents.profile.save" (SaveParams) -> Profile, OWNER;
    /// An agent proposes a new one, on a card its person answers.
    Create = "agents.create" (CreateParams) -> AskedCreation, AGENT;
    Approve = "agents.create.approve" (CardParams) -> Created, OWNER;
    /// The conversation of one, made again when it was lost.
    Open = "agents.open" (MochiParams) -> Opened, DEVICE;
    PutPicture = "agents.picture.put" (PutPictureParams) -> Picture, AGENT;
    GetPicture = "agents.picture.get" (Picture) -> PictureData, DEVICE;
    SetAvatar = "agents.avatar.set" (SetAvatarParams) -> Profile, AGENT;
    GetConfig = "agents.runtime.get" (MochiParams) -> Config, DEVICE;
    Configure = "agents.runtime.configure" (ConfigureParams) -> Profile, OWNER;
    SetLimits = "agents.limits.set" (Limits) -> Limits, OWNER;
    SetGrants = "agents.accounts.set" (GrantsParams) -> Vec<Grant>, OWNER;
    /// Its agent begins a session that knows only what its files say.
    NewSession = "agents.session.new" (NewSessionParams) -> NewSessionAnswer, AGENT;
    GetBrain = "agents.brain.get" (Who) -> Brain, DEVICE | AGENT;
    SaveBrain = "agents.brain.save" (SaveBrainParams) -> Brain, OWNER;
    /// Moves the folders of all of them.
    SetRoot = "agents.brain.root" (RootParams) -> Root, OWNER;
    PutOnDesk = "agents.watch" (WatchParams) -> Option<Watch>, AGENT;
    Entrust = "agents.entrust" (EntrustParams) -> Option<Entrusted>, OWNER;
    /// Something outside Boite tells it something.
    Tell = "agents.event" (TellParams) -> Told, DEVICE;
}

/// The mochi a call is about: the one it names, or the one whose conversation it comes from.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Who {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub agent_id: Option<MochiId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    /// Only the desk of this one, or none.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub desk: Option<Option<MochiId>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<MochiId>,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_revision: Option<u64>,
    /// The fields of a [`Draft`] that are given: another keeps what it was, and `null` empties one.
    pub value: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateParams {
    pub thread_id: ThreadId,
    pub name: String,
    #[serde(default, skip_serializing_if = "none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub projects: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskedCreation {
    pub question_id: QuestionId,
    pub setting: SettingAsk,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    pub agent: Profile,
    pub thread_id: Option<ThreadId>,
}

/// What a newcomer is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bearings {
    pub name: String,
    pub domain: String,
    pub instructions: String,
    pub selection: Selection,
    pub project_ids: Vec<ProjectId>,
}

/// A card the person agrees with, and the value they chose instead when it is another.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardParams {
    pub thread_id: ThreadId,
    pub question_id: QuestionId,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Value>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MochiParams {
    pub agent_id: MochiId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutPictureParams {
    pub data_url: String,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Picture {
    pub avatar: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureData {
    pub data_url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAvatarParams {
    pub thread_id: ThreadId,
    /// Its id or its name. The one that asks, when there is none.
    #[serde(default, skip_serializing_if = "none")]
    pub agent: Option<String>,
    pub avatar: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureParams {
    pub agent_id: MochiId,
    pub expected_revision: u64,
    pub config: Config,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantsParams {
    pub grants: Vec<Grant>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionParams {
    #[serde(flatten)]
    pub who: Who,
    /// What it tells the session that comes.
    #[serde(default, skip_serializing_if = "none")]
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionAnswer {
    pub agent_id: MochiId,
    pub thread_id: ThreadId,
    pub when: When,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    Done,
    TurnEnd,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBrainParams {
    pub agent_id: MochiId,
    pub expected_revision: String,
    pub instructions: String,
    pub memory: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RootParams {
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchParams {
    #[serde(flatten)]
    pub who: Who,
    pub watch_thread_id: ThreadId,
    pub watched: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntrustParams {
    pub thread_id: ThreadId,
    pub agent_id: Option<MochiId>,
    #[serde(default, skip_serializing_if = "none")]
    pub objective: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TellParams {
    /// Its id or its name.
    pub agent: String,
    /// What it is about: it takes the place of one of the same key that still waits.
    #[serde(default, skip_serializing_if = "none")]
    pub key: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Told {
    pub agent_id: MochiId,
    pub key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reading {
    pub key: String,
    pub value: Value,
    #[serde(default, skip_serializing_if = "none")]
    pub choices: Option<Vec<Choice>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// A turn that a call began.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Began {
    pub turn_id: TurnId,
}
