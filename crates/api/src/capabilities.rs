//! What a person can do to a conversation right now, and why not when they cannot.

use crate::{AGENT, DEVICE, ThreadId, call::methods, threads::ThreadParams};
use serde::{Deserialize, Serialize};

methods! {
    /// Starts nothing.
    Get = "threads.capabilities" (ThreadParams) -> Capabilities, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub thread_id: ThreadId,
    pub provider_id: String,
    pub protocol: Option<String>,
    pub selection_version: u64,
    pub steering: Capability,
    pub compaction: Capability,
    pub images: Capability,
    pub plan: Capability,
    pub approvals: Capability,
    pub questions: Capability,
    pub btw: Capability,
    pub fork: Ways,
    pub rewind: Ways,
    pub session_preparation: Capability,
    pub background_observations: Capability,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Capability {
    pub supported: bool,
    pub available: bool,
    pub reason: Option<Reason>,
}

/// In the agent's own conversation, or in a new one that is told.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Ways {
    pub native: Capability,
    pub seeded: Capability,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Unsupported,
    ProviderUnavailable,
    ProviderDisabled,
    AccountUnavailable,
    Archived,
    /// It is that of a mochi.
    AgentSession,
    Busy,
    NotRunning,
    NoSession,
    NoCheckpoint,
    NoRequest,
    NoHistory,
}
