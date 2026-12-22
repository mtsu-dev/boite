//! What a person shares with every agent beside the guide of Boite.

use crate::{
    Audience, DEVICE, Empty, OWNER, Time,
    call::{events, methods},
    none, threads,
};
use serde::{Deserialize, Serialize};

methods! {
    /// The skills that only a person calls, for the composer.
    Commands = "brain.commands" (Empty) -> Vec<threads::Command>, DEVICE;
    Get = "brain.status" (Empty) -> Status, OWNER;
    Configure = "brain.configure" (Config) -> Status, OWNER;
}

events! {
    Config = "brain.configured", |_| Audience::Everyone, OWNER;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// The folder of their instructions and skills.
    pub path: Option<String>,
    pub enabled: bool,
    /// Whether an agent is told what Boite is. It is, unless this says no.
    #[serde(default, skip_serializing_if = "none")]
    pub boite_guide: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub config: Config,
    pub entries: [Empty; 0],
    pub problems: [String; 0],
    pub git: Option<Empty>,
    pub last_sync: Option<Time>,
}
