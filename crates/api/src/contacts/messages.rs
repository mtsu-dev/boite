//! What two owners write to each other.

use crate::{Time, is_false, none, rules::here};
use serde::{Deserialize, Serialize};

/// How many messages of one contact wait to be read before it is asked to stop.
pub const UNREAD: u32 = 2000;
/// How many messages a client may ask the fate of at once.
pub const PENDING: usize = 2000;
/// The longest message, in characters.
pub const LONGEST: usize = 4000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// Whether the mochi there is spoken to as well. Without it, it is between the two owners alone.
    #[serde(default, skip_serializing_if = "none")]
    pub chat: Option<Chat>,
    pub seq: i64,
    pub id: String,
    pub direction: Direction,
    pub text: String,
    pub at: Time,
    pub status: Status,
    #[serde(default, skip_serializing_if = "is_false")]
    pub inbox_full: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chat {
    /// Every mochi of both sides may read it.
    Human,
    /// The mochi of the other side is asked to answer.
    Mention,
    /// A mochi wrote it.
    Operator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    In,
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pending,
    /// It left, and the other side may have it.
    Sending,
    Delivered,
    Rejected,
    Cancelled,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryParams {
    pub core_id: String,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "here")]
    pub before: Option<i64>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "here")]
    pub after: Option<i64>,
    /// Messages of this side whose fate the client does not know yet. With `after` only.
    #[serde(default, deserialize_with = "here", skip_serializing_if = "none")]
    pub pending: Option<Vec<i64>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub messages: Vec<Message>,
    pub more: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub updates: Option<Vec<Fate>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fate {
    pub seq: i64,
    pub status: Status,
    #[serde(default, skip_serializing_if = "is_false")]
    pub inbox_full: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SayParams {
    pub core_id: String,
    /// A repeated one makes no second message.
    pub request_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub chat: Option<Chat>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    pub core_id: String,
    /// The last message that was read.
    pub through: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    pub core_id: String,
    pub request_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Taken {
    pub cancelled: bool,
}
