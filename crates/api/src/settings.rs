//! Settings: one document, whose absent fields hold their defaults.

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, Empty,
    call::{events, methods},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Minutes an agent process stays ready after its turn. Zero closes it at once.
    pub warm_process_minutes: u32,
    /// How many turns run at the same time, `null` for no limit.
    pub max_concurrent_turns: Option<u32>,
    /// Settings the core only keeps for the clients.
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { warm_process_minutes: 0, max_concurrent_turns: None, more: Map::new() }
    }
}

methods! {
    Get = "settings.get" (Empty) -> Settings, DEVICE | AGENT;
    Set = "settings.set" (Map<String, Value>) -> Settings, DEVICE;
}

events! {
    Changed = "settings.changed", |_| Everyone;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changed(pub Settings);
