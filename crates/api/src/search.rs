//! Finding what was said, in any conversation.

use crate::{DEVICE, MessageId, ThreadId, Time, call::methods, messages::Role, none, rules::Whole};
use serde::{Deserialize, Serialize};

methods! {
    Search = "threads.search" (SearchParams) -> Found, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    /// Words, in any order. Those between quotes are one phrase.
    pub query: String,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<Whole<1, 50>>,
    /// They are searched unless this is false.
    #[serde(default, skip_serializing_if = "none")]
    pub include_archived: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Found {
    pub query: String,
    /// The best message of each conversation, the best first.
    pub matches: Vec<Match>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub role: Role,
    pub snippet: String,
    pub message_created_at: Time,
    pub score: f64,
}
