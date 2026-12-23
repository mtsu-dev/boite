//! The tally of the Whip: each crack of it, and on which conversation.

use crate::{DEVICE, ProjectId, ThreadId, Time, call::methods};
use serde::{Deserialize, Serialize};

methods! {
    /// One more, on the conversation that is open.
    Record = "whips.record" (RecordParams) -> Recorded, DEVICE;
    /// Those of some days.
    Stats = "whips.stats" (StatsParams) -> Tally, DEVICE;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordParams {
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Recorded {
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StatsParams {
    /// The moments that part the days, as [`crate::usage::HistoryParams`] has them.
    pub edges: Vec<Time>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub edges: Vec<Time>,
    /// How many came between each edge and the next.
    pub buckets: Vec<u64>,
    pub total: u64,
    /// How many of them were on no conversation that can be named.
    pub unattributed: u64,
    /// The ten that had the most, those first.
    pub threads: Vec<OfThread>,
    pub models: Vec<OfModel>,
    /// Since ever.
    pub all_time: u64,
    pub last_at: Option<Time>,
}

/// A conversation as it was at its last one.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfThread {
    pub thread_id: ThreadId,
    pub title: String,
    pub project_id: Option<ProjectId>,
    pub provider_id: String,
    pub model: Option<String>,
    pub count: u64,
    pub last_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfModel {
    pub provider_id: String,
    pub model: Option<String>,
    pub count: u64,
}
