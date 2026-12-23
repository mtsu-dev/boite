//! What the user sees in the app, for an agent that is asked about it: labels, states and numbers, never a key, an
//! address with its credentials or a whole email.

use super::InboxRow;
use crate::{ThreadId, Time, accounts::QuotaStatus, installs, none, threads::ThreadStatus};
use serde::{Deserialize, Serialize};

/// The parts there are, as a wrong one is told.
pub const DOMAINS: &str = "summary, limits, machines, updates, inbox, tasks, version, route";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateParams {
    /// An owner names none.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    pub domain: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "domain", rename_all = "camelCase")]
pub enum Reading {
    Summary { summary: Box<Summary> },
    Limits { limits: Vec<Limit> },
    Machines { machines: Vec<Machine> },
    Updates { updates: Updates },
    Inbox { inbox: Vec<InboxRow> },
    Tasks { tasks: Vec<Task> },
    Version { version: Version },
    Route { route: Route },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub version: String,
    pub channel: String,
    /// The updates it follows, once something looks for them.
    pub track: Option<String>,
    pub platform: String,
    pub arch: String,
    pub build: String,
    /// The version of Bun, for the TypeScript core.
    pub bun: Option<String>,
}

/// The plan of an account, as the page of limits draws it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub provider: String,
    pub account: String,
    pub status: QuotaStatus,
    pub windows: Vec<Bar>,
    /// The gateway said so, not the provider.
    pub gateway: bool,
    pub checked_at: Option<Time>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bar {
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Option<Time>,
}

/// A machine of the group, or a device that is paired.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub kind: MachineKind,
    pub name: String,
    #[serde(rename = "self")]
    pub is_self: bool,
    pub os: Option<String>,
    /// Of another machine: it answered since this core started.
    pub reached: Option<bool>,
    pub last_seen_at: Option<Time>,
    /// Of a device: it is connected.
    pub current: Option<bool>,
    pub version: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MachineKind {
    Machine,
    Device,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updates {
    pub version: String,
    pub channel: String,
    pub server: Option<AppUpdate>,
    pub desktop: Option<AppUpdate>,
    pub agents: Vec<AgentUpdate>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppUpdate {
    pub phase: String,
    pub version: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdate {
    pub provider: String,
    pub name: String,
    pub route: installs::Route,
    pub installed: Option<String>,
    pub available: Option<String>,
    /// The app proposes it: the user did not skip it.
    pub offered: bool,
    pub state: installs::UpdateState,
    pub error: Option<String>,
    pub checked_at: Option<Time>,
}

/// A conversation whose agent has processes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub thread_id: ThreadId,
    pub title: String,
    pub status: ThreadStatus,
    pub processes: u32,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
}

/// How the agents reach their providers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Route {
    pub gateway: Option<Gateway>,
    pub providers: Vec<Carried>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gateway {
    pub name: String,
    pub enabled: bool,
    pub mode: String,
    pub origin: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Carried {
    pub id: String,
    pub name: String,
    pub via_gateway: bool,
}

/// All of it on one screen.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Summary {
    pub version: Version,
    pub route: RouteCount,
    pub machines: MachineCount,
    pub updates: UpdateCount,
    pub inbox: InboxCount,
    pub limits: LimitCount,
    pub tasks: TaskCount,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteCount {
    pub gateway: Option<String>,
    pub providers: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MachineCount {
    pub online: usize,
    pub total: usize,
    pub devices: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct UpdateCount {
    pub failing: usize,
    pub available: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct InboxCount {
    pub needs: usize,
    pub updates: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LimitCount {
    pub accounts: usize,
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
pub struct TaskCount {
    pub processes: u32,
    pub memory_bytes: u64,
}
