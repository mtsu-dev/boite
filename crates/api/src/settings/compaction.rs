//! When a conversation is made shorter by itself, and how long its cache is kept warm.

use crate::{
    none,
    rules::{Items, Whole, given, written},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoCompact {
    /// `null` leaves only the moments.
    pub tokens: Option<Whole<1_000, 10_000_000>>,
    pub moments: Items<Moment, 3>,
    /// The smallest conversation worth it before its cache lapses: any for `null`, the choice of Boite when absent.
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub cache_expiry_min_tokens: Option<Option<Whole<1_000, 10_000_000>>>,
    /// The shortest life of a cache that is worth it, in the same way.
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub cache_expiry_min_cache_seconds: Option<Option<Whole<60, 86_400>>>,
}

impl Default for AutoCompact {
    fn default() -> Self {
        let moments = Items(vec![Moment::CacheExpiry]);
        Self { tokens: None, moments, cache_expiry_min_tokens: None, cache_expiry_min_cache_seconds: None }
    }
}

/// When a conversation may be compacted without anybody waiting for it, in the order that settings keep them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Moment {
    TurnEnd,
    /// The agent has answered, and waits for work it left running.
    Background,
    CacheExpiry,
}

/// Rules of their own, in place of the ones above.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompactionByType {
    #[serde(skip_serializing_if = "none")]
    pub agent: Option<CompactionPolicy>,
    #[serde(skip_serializing_if = "none")]
    pub subagent: Option<CompactionPolicy>,
    #[serde(skip_serializing_if = "none")]
    pub bot: Option<CompactionPolicy>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionPolicy {
    pub auto_compact: Option<AutoCompact>,
    pub background_compaction: bool,
    #[serde(default, deserialize_with = "written", skip_serializing_if = "none")]
    pub compaction_summary: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CacheKeepalive {
    pub hours: Whole<1, 24>,
}
