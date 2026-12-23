//! How Boite is used, counted for its makers when the owner of a machine agrees to it.

use crate::{Empty, OWNER, call::methods, is_false};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

methods! {
    Get = "telemetry.state" (Empty) -> State, OWNER;
    Configure = "telemetry.configure" (Choice) -> State, OWNER;
    /// All that is kept about this machine.
    Export = "telemetry.export" (Empty) -> Map<String, Value>, OWNER;
    /// Asks again for what has to be deleted.
    RetryForget = "telemetry.retryForget" (Empty) -> State, OWNER;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    /// Counts under an id that changes every day.
    Basic,
    /// More about each turn, under an id of this machine.
    Enhanced,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub mode: Mode,
    /// Somebody chose where it says that the choice itself is counted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub count_choice: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// What is really sent, whatever was chosen.
    pub mode: Mode,
    /// This build has somewhere to send it to.
    pub configured: bool,
    pub pending_deletion: bool,
    /// Nobody chose yet.
    #[serde(default, skip_serializing_if = "is_false")]
    pub undecided: bool,
}
