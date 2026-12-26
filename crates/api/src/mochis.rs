//! Mochis: agents with a name, a memory and habits, each in one conversation that never ends.
//!
//! What one does regularly is in [`routines`](crate::routines), what it keeps in files in
//! [`notebooks`](crate::notebooks).

mod desk;
mod profile;
mod status;

pub use desk::*;
pub use profile::*;
pub use status::*;

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, MochiId, MochiSessionId, OWNER, QuestionId, ThreadId, Time, TurnId,
    call::{events, methods},
    mails::Mailbox,
    none,
    remote::Access,
    routines::Routine,
    rules::given,
    settings::Requested,
    triggers::Trigger,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: u64,
    pub profiles: Vec<Profile>,
    pub sessions: Vec<Session>,
    pub routines: Vec<Routine>,
    pub status: Vec<Status>,
    pub watches: Vec<Watch>,
    pub remote_accesses: Vec<Access>,
    pub triggers: Vec<Trigger>,
    pub mailboxes: Vec<Mailbox>,
    pub account_grants: Vec<Grant>,
    pub limits: Limits,
    pub entrusted: Vec<Entrusted>,
    pub brain_root: Root,
}

/// The folder that holds theirs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    pub path: String,
    pub custom: bool,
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
    /// An agent makes a new one, or proposes it on a card its person answers: the settings say which.
    Create = "agents.create" (CreateParams) -> CreateAnswer, AGENT;
    Approve = "agents.create.approve" (CardParams) -> Created, OWNER;
    /// The conversation of one, made again when it was lost.
    Open = "agents.open" (MochiParams) -> Opened, DEVICE;
    PutPicture = "agents.picture.put" (PutPictureParams) -> Picture, AGENT;
    GetPicture = "agents.picture.get" (Picture) -> PictureData, DEVICE;
    SetAvatar = "agents.avatar.set" (SetAvatarParams) -> Profile, AGENT;
    GetConfig = "agents.runtime.get" (MochiParams) -> Config, DEVICE;
    Configure = "agents.runtime.configure" (ConfigureParams) -> Profile, OWNER;
    /// The one that comes with Boite, made if there is none.
    Ensure = "agents.builtin.ensure" (EnsureParams) -> Profile, OWNER;
    /// It begins again: what it knew and how it was set are gone.
    Reset = "agents.builtin.reset" (ResetParams) -> Profile, OWNER;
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

/// Only a new one takes the name and the model.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnsureParams {
    pub kind: Builtin,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub selection: Option<Selection>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetParams {
    pub agent_id: MochiId,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub selection: Option<Selection>,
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
pub struct Created {
    pub agent: Profile,
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CreateAnswer {
    #[serde(deserialize_with = "crate::apart")]
    Made(Box<Created>),
    #[serde(deserialize_with = "crate::apart")]
    Asked(Box<Requested>),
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
