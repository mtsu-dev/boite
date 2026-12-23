//! What the user sees in the app, one page at a time, as an agent may read it: labels, states and numbers. No key, no
//! credential of a gateway and no whole address of a person is in it.

use crate::{
    ThreadId, Time,
    accounts::QuotaStatus,
    installs::{Route, UpdateState},
    none,
    settings::ProxyMode,
    threads::ThreadStatus,
    update,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateParams {
    /// An owner names none.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    pub domain: Domain,
}

/// The pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Domain {
    Summary,
    Limits,
    Machines,
    Updates,
    Inbox,
    Tasks,
    Version,
    Route,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "domain", rename_all = "camelCase")]
pub enum Reading {
    Summary { summary: Summary },
    Limits { limits: Vec<Limit> },
    Machines { machines: Vec<Machine> },
    Updates { updates: Updates },
    Inbox { inbox: Vec<InboxRow> },
    Tasks { tasks: Vec<Task> },
    Version { version: Version },
    Route { route: Way },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub version: String,
    pub channel: String,
    /// The updates it follows, when it takes them by itself.
    pub track: Option<update::Channel>,
    pub platform: String,
    pub arch: String,
    pub build: String,
    /// The version of Bun, for the TypeScript core.
    pub bun: Option<String>,
}

/// An account and how much of its plan was used, when it was last read.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub provider: String,
    pub account: String,
    pub status: QuotaStatus,
    pub windows: Vec<Window>,
    /// Read from the gateway, and not from the provider.
    pub gateway: bool,
    pub checked_at: Option<Time>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// One of the group, or this one alone.
    Machine,
    /// Something that was paired.
    Device,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub kind: Kind,
    pub name: String,
    #[serde(rename = "self")]
    pub own: bool,
    pub os: Option<String>,
    /// Whether another machine answered since this core started.
    pub reached: Option<bool>,
    pub last_seen_at: Option<Time>,
    /// Whether a device is connected now.
    pub current: Option<bool>,
    pub version: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updates {
    pub version: String,
    pub channel: String,
    pub server: Option<AppUpdate>,
    pub desktop: Option<AppUpdate>,
    pub agents: Vec<AgentStands>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppUpdate {
    pub phase: update::Phase,
    pub version: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStands {
    pub provider: String,
    pub name: String,
    pub route: Route,
    pub installed: Option<String>,
    pub available: Option<String>,
    /// The app offers it: nobody said no to it, and nothing is being done about it.
    pub offered: bool,
    pub state: UpdateState,
    pub error: Option<String>,
    pub checked_at: Option<Time>,
}

/// A conversation that waits for the user, or has something new to read.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxRow {
    pub thread_id: ThreadId,
    pub title: String,
    pub project: Option<String>,
    pub kind: News,
    pub section: Section,
    /// A child in the same case as the row above, its parent's.
    pub nested: bool,
    pub at: Time,
}

/// Why it is there, the first of these first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum News {
    Question,
    Permission,
    Failed,
    /// Its agent put it in Done, and nobody read its last answer yet.
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    Needs,
    Updates,
}

/// A conversation and what its processes use now.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub thread_id: ThreadId,
    pub title: String,
    pub status: ThreadStatus,
    pub processes: u32,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
}

/// The way of the agents to those who sell them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Way {
    pub gateway: Option<Gateway>,
    pub providers: Vec<Served>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gateway {
    pub name: String,
    pub enabled: bool,
    pub mode: ProxyMode,
    pub origin: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Served {
    pub id: String,
    pub name: String,
    pub via_gateway: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Summary {
    pub version: Version,
    pub route: RouteSum,
    pub machines: MachineSum,
    pub updates: UpdateSum,
    pub inbox: InboxSum,
    pub limits: LimitSum,
    pub tasks: TaskSum,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteSum {
    pub gateway: Option<String>,
    pub providers: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MachineSum {
    /// This one counts.
    pub online: usize,
    pub total: usize,
    pub devices: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct UpdateSum {
    pub failing: usize,
    pub available: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct InboxSum {
    pub needs: usize,
    pub updates: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LimitSum {
    pub accounts: usize,
    /// The window that is used the most.
    pub highest: Option<Highest>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Highest {
    pub provider: String,
    pub account: String,
    pub label: String,
    pub used_percent: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSum {
    pub processes: u32,
    pub memory_bytes: u64,
}
