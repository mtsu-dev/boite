//! What the chat apps of this machine show of its work, in the profile of the person.

use crate::{
    Audience, OWNER, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};

methods! {
    /// From the desktop app of this machine. It is over when that app leaves.
    Set = "presence.set" (SetParams) -> Status, OWNER;
}

events! {
    Status = "presence.status", |_| Audience::Everyone, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetParams {
    pub activity: Option<Activity>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Activity {
    pub details: String,
    #[serde(default, skip_serializing_if = "none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub started_at: Option<Time>,
    /// What the button to the page of Boite says. There is none without.
    #[serde(default, skip_serializing_if = "none")]
    pub button: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub active: bool,
    /// Those that show it.
    pub targets: Vec<Target>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub socket: String,
    /// The account there, when it says so.
    pub user: Option<String>,
}
