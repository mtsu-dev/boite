//! The hooks of a person: the scripts that an agent runs by itself on what happens to it.

use crate::{
    AccountId, Audience, Empty, OWNER, ThreadId, Time,
    call::{events, methods},
};
use serde::{Deserialize, Serialize};

methods! {
    /// Where each agent of this machine reads them, and what an account of its own misses of its person.
    Read = "hooks.status" (Empty) -> Status, OWNER;
}

events! {
    Changed = "hooks.changed", |_| Audience::Everyone, OWNER;
}

/// A hook did not simply pass: [`Read`] has it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Changed {
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    /// When this core began to count.
    pub since: Time,
    pub providers: Vec<Provider>,
    /// The runs that did not pass, the newest first.
    pub recent: Vec<Run>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub at: Time,
    pub provider_id: String,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    #[serde(flatten)]
    pub ran: Ran,
}

/// What came of a hook, as its agent tells it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Ran {
    /// The agent's own name for what it runs on.
    pub event: String,
    /// What the agent calls the hook, or the file it comes from.
    pub name: String,
    pub outcome: Outcome,
    pub message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    /// It refused what it was asked about.
    Blocked,
    Failed,
    /// It ended the turn.
    Stopped,
    /// The agent has it and does not run it, because nobody reviewed it.
    Skipped,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub provider_id: String,
    pub name: String,
    pub runs_hooks: bool,
    /// Whether each run is seen here, and the numbers below mean something.
    pub reports: bool,
    pub sources: Vec<Source>,
    pub accounts: Vec<Shared>,
    #[serde(flatten)]
    pub counts: Counts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub runs: u32,
    /// Those that stopped a turn are among them.
    pub blocked: u32,
    pub failed: u32,
    pub skipped: u32,
}

/// A file or a folder that an agent reads hooks from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub path: String,
    pub format: Format,
    /// How many are there. `None` when there is no such file, or it cannot be read.
    pub count: Option<usize>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// JSON, with the hooks of each event.
    Events,
    /// A folder of scripts and packages, each of which may have some.
    Modules,
}

/// An account with a folder of its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shared {
    pub account_id: AccountId,
    pub label: String,
    pub problems: Vec<Missed>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Missed {
    pub path: String,
    pub message: String,
}
