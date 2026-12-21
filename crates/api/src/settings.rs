//! Settings: one document, whose absent fields hold their defaults.

use crate::{
    Audience::Everyone,
    DEVICE, Empty, OWNER,
    call::{events, methods},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Minutes an agent process stays ready after its turn. Zero closes it at once.
    pub warm_process_minutes: u32,
    /// Settings the core only keeps for the clients.
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

methods! {
    Get = "settings.get" (Empty) -> Settings, DEVICE;
    Set = "settings.set" (Map<String, Value>) -> Settings, OWNER;
}

events! {
    Updated = "settings.updated", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Settings);
