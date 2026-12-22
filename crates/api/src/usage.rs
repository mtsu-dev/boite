//! What the agents spent: tokens, and what these cost at the public prices.

use crate::{DEVICE, ProjectId, ThreadId, Time, TurnId, call::methods, none, rules::given, turns::Usage};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How many turns [`OfThread`] tells one by one, the last ones.
pub const MOST_TURNS: usize = 2000;
/// A year of days, and the end of the last one.
pub const MOST_EDGES: usize = 367;

methods! {
    /// Since ever, at what the agents said that it cost.
    Get = "usage.get" (GetParams) -> Totals, DEVICE;
    /// The turns that ended in some days, by day and by model.
    History = "usage.history" (HistoryParams) -> Past, DEVICE;
    /// The turns of one conversation.
    OfThread = "usage.thread" (ThreadParams) -> Detail, DEVICE;
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub by_thread: HashMap<ThreadId, Usage>,
    pub total: Usage,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryParams {
    /// The moments that part the days, or any other spans: only the client knows when a day starts where it is.
    pub edges: Vec<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub provider_id: Option<String>,
    /// `null` is for the conversations that belong to no project.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub project_id: Option<Option<ProjectId>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Past {
    pub edges: Vec<Time>,
    pub rows: Vec<Row>,
    /// Those that spent the most, by tokens, by cost and by turns, in no order.
    pub threads: Vec<Spender>,
    /// All of them, whichever one was asked for.
    pub projects: Vec<Project>,
    pub pricing: Pricing,
    /// What of all this was spent in incognito conversations.
    pub incognito: Usage,
}

/// The turns of one model that ended between two edges.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub bucket: usize,
    pub provider_id: String,
    pub model: Option<String>,
    pub turns: u64,
    /// How many of them said what they used.
    pub reported: u64,
    /// How many of them have a cost.
    pub priced: u64,
    pub usage: Usage,
    pub price: Option<Price>,
}

/// The public price of a model, by the name it was found under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub model: String,
    pub rates: Rates,
}

/// In dollars, for a million tokens.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spender {
    pub thread_id: ThreadId,
    pub title: String,
    pub project_id: Option<ProjectId>,
    pub provider_id: String,
    pub archived: bool,
    pub turns: u64,
    pub usage: Usage,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub project_id: Option<ProjectId>,
    pub name: Option<String>,
    /// It was taken off the list. What was spent there still counts.
    pub removed: bool,
    pub turns: u64,
    pub usage: Usage,
}

/// Which prices these are.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pricing {
    pub origin: Origin,
    pub source: String,
    pub updated_at: Time,
    pub models: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Live,
    /// Those that came with this build.
    Bundled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadParams {
    pub thread_id: ThreadId,
    /// Only the first and the last count.
    pub edges: Vec<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub provider_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Detail {
    pub thread: Spender,
    pub reported: u64,
    pub priced: u64,
    /// Oldest first.
    pub turns: Vec<Spent>,
    /// Older ones are left out.
    pub truncated: bool,
    /// The conversations it started, the most expensive first.
    pub children: Vec<Spender>,
}

/// One turn.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spent {
    pub turn_id: TurnId,
    pub finished_at: Time,
    pub provider_id: String,
    pub model: Option<String>,
    pub usage: Option<Usage>,
    pub price: Option<Price>,
}
