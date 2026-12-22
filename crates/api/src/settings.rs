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
    /// Days a conversation marked done stays before it is deleted. Zero is for ever.
    pub thread_done_retention_days: u32,
    /// Days a deleted one can still be brought back. Zero is for ever.
    pub thread_deletion_retention_days: u32,
    /// When a conversation is compacted by itself.
    pub auto_compact: Option<AutoCompact>,
    /// Whether a turn that used up the plan goes on by itself once it is back.
    pub auto_resume_limited_threads: bool,
    /// Settings the core only keeps for the clients.
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoCompact {
    /// How full the window may be.
    pub tokens: Option<u64>,
    pub moments: Vec<CompactMoment>,
    /// Conditions of `cache-expiry`.
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompactMoment {
    TurnEnd,
    /// The turn ended and left something running.
    Background,
    /// Just before the provider forgets the conversation. This core does not know that moment yet.
    CacheExpiry,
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
