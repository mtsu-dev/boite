//! A project here and one of a contact that belong together: their agents find and read each other's conversations, and
//! each owner may let the agents of the other work on this machine. Each side decides on its own part alone.

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, Done, OWNER, ThreadId, Time,
    call::{events, methods},
    letters::{Address, End},
    none,
    talk::{Contact, Match, Page, Transcript},
    threads::{PermissionMode, ThreadParams},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::contacts::SharedProject as Place;

mod access;
mod work;

pub use access::*;
pub use work::*;

methods! {
    /// The associations of the project of a conversation.
    List = "sharedProjects.list" (ThreadParams) -> Vec<View>, DEVICE | AGENT;
    Get = "sharedProjects.get" (Scope) -> View, DEVICE | AGENT;
    /// Proposes one to the owner of the other project. It lets nobody read or work.
    Offer = "sharedProjects.offer" (OfferParams) -> View, OWNER;
    Decide = "sharedProjects.decide" (DecideParams) -> View, OWNER;
    Revoke = "sharedProjects.revoke" (RevokeParams) -> View, OWNER;
    /// What the other side may do here.
    Configure = "sharedProjects.configure" (ConfigureParams) -> View, OWNER;
    /// The conversations of both sides.
    Threads = "sharedProjects.threads" (Scope) -> Listed, DEVICE | AGENT;
    Search = "sharedProjects.search" (SearchParams) -> Matches, DEVICE | AGENT;
    Read = "sharedProjects.read" (ReadParams) -> Transcript, DEVICE | AGENT;
    /// Whether the client hears of what changes in one.
    Subscribe = "sharedProjects.subscribe" (SubscribeParams) -> Done, DEVICE | AGENT;
}

events! {
    /// Something in an association is not what it was. Only the clients that asked hear it.
    Changed = "sharedProjects.changed", |_| Everyone, DEVICE | AGENT;
}

/// A conversation of one of the two projects, with the address that letters to it have.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRef {
    pub project: Place,
    pub thread_id: End,
    pub address: Address,
}

impl ThreadRef {
    /// The conversation that has this id where the project is. Letters go to the machine that answers for it.
    #[must_use]
    pub fn new(project: Place, thread_id: End) -> Self {
        let is_there = project.owner_core_id == project.core_id;
        let called = if is_there { None } else { thread_id.through(&project.core_id).ok() };
        let address =
            Address { core_id: project.owner_core_id.clone(), thread_id: called.unwrap_or_else(|| thread_id.clone()) };
        Self { project, thread_id, address }
    }

    /// The one that letters reach by this id, if it can be of the project.
    #[must_use]
    pub fn called(project: Place, id: &End) -> Option<Self> {
        let is_there = project.owner_core_id == project.core_id;
        let thread_id = if is_there { id.clone() } else { id.on(&project.core_id)? };
        Some(Self::new(project, thread_id))
    }
}

/// Who asks, as the core of that one says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Actor {
    Human { project: Place },
    Agent { project: Place, thread_id: End, address: Address, agent: String },
}

impl Actor {
    #[must_use]
    pub fn project(&self) -> &Place {
        match self {
            Self::Human { project } | Self::Agent { project, .. } => project,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Pending,
    Active,
    Declined,
    /// It never comes back: another one is made.
    Revoked,
}

/// What one side lets the other do. Each change of it has the next number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    pub project: Place,
    pub revision: u64,
    /// What an older version shared a board with. Nothing reads it.
    #[serde(default)]
    pub board: bool,
    pub compute: Compute,
    pub revoked_at: Option<Time>,
}

impl Access {
    #[must_use]
    pub fn new(project: Place) -> Self {
        Self { project, revision: 1, board: false, compute: Compute::default(), revoked_at: None }
    }
}

/// How the agents of the other side may work here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Compute {
    pub enabled: bool,
    /// The profiles of children that they may take, by their ids.
    pub profiles: Vec<String>,
    pub permission_mode: PermissionMode,
    /// How many at once. Without it only what the machine carries counts.
    pub max_concurrent: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shared {
    pub id: String,
    /// That of whoever proposed it, then the other.
    pub projects: [Place; 2],
    pub authority: Place,
    pub state: State,
    pub access: [Access; 2],
    pub created_at: Time,
    pub updated_at: Time,
}

/// One as this owner sees it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct View {
    pub shared: Shared,
    pub local: Place,
    pub remote: Place,
    pub contact: Named,
    pub connection: Connection,
    pub protection: Protection,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub core_id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Connection {
    Connected,
    Offline,
    /// The side that proposed it does not answer.
    AuthorityUnavailable,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Protection {
    pub default_deny: bool,
    /// How many files are lent all the same.
    pub active_overrides: usize,
    pub reviewer: Reviewer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reviewer {
    Off,
    Idle,
    Reviewing,
    Unavailable,
}

/// A conversation here that asks, and the association it asks about.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub thread_id: ThreadId,
    pub shared_project_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferParams {
    pub core_id: String,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
    pub remote: Place,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideParams {
    pub shared_project_id: String,
    pub accept: bool,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeParams {
    pub shared_project_id: String,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureParams {
    pub shared_project_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub compute: Option<Compute>,
    /// The conversation whose profiles they take.
    #[serde(default, skip_serializing_if = "none")]
    pub compute_thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub reviewer: Option<ReviewConfig>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedThread {
    #[serde(rename = "ref")]
    pub place: ThreadRef,
    pub agent: Contact,
    pub machine: String,
    pub read_threads: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listed {
    pub threads: Vec<SharedThread>,
    /// The side that did not answer.
    pub unavailable: Vec<Place>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub query: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Matches {
    pub matches: Vec<Match>,
    pub unavailable: Vec<Place>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadParams {
    #[serde(flatten)]
    pub scope: Scope,
    #[serde(flatten)]
    pub asked: ReadAsked,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadAsked {
    pub target: ThreadRef,
    #[serde(flatten)]
    pub page: Page,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubscribeParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Threads,
    Compute,
    Access,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changed {
    #[serde(flatten)]
    pub scope: Scope,
    pub kinds: Vec<Kind>,
}

/// What one core asks the other about an association. `params` are those of its method.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub method: String,
    pub request_id: String,
    /// Of an offer: all of it.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<Shared>,
    #[serde(default, skip_serializing_if = "none")]
    pub shared_project_id: Option<String>,
    /// Of a decision.
    #[serde(default, skip_serializing_if = "none")]
    pub accept: Option<bool>,
    /// What the asked side lets the other do, as the asker knows it.
    #[serde(default, skip_serializing_if = "none")]
    pub grant_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<Actor>,
    #[serde(default, skip_serializing_if = "none")]
    pub params: Option<Value>,
    #[serde(default, skip_serializing_if = "none")]
    pub route: Option<Route>,
}

impl Asked {
    /// From which project it comes and for which it is, if it says so.
    #[must_use]
    pub fn between(&self) -> Option<Route> {
        if self.method != "offer" {
            return self.route.clone();
        }
        let [source, target] = self.project.as_ref()?.projects.clone();
        Some(Route { source, target })
    }
}

/// From which project to which, for a machine that hands it on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub source: Place,
    pub target: Place,
}
