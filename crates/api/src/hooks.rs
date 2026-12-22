//! The hooks of a person: the scripts that an agent runs by itself on what happens to it.

use crate::{AccountId, Empty, OWNER, Time, call::methods};
use serde::{Deserialize, Serialize};

methods! {
    /// Where each agent of this machine reads them, and what an account of its own misses of its person.
    Read = "hooks.status" (Empty) -> Status, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub since: Time,
    pub providers: Vec<Provider>,
    /// The runs that did not pass. No agent tells this core of one.
    pub recent: [(); 0],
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
    pub runs: u32,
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
