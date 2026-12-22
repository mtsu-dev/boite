//! What runs and what waits its turn, across every conversation.

use crate::{
    Audience::Everyone,
    DEVICE, Empty, ThreadId, Time, TurnId,
    call::{events, methods},
    none,
    turns::QueueHold,
};
use serde::{Deserialize, Serialize};

methods! {
    Get = "scheduler.get" (Empty) -> Schedule, DEVICE;
}

events! {
    Schedule = "scheduler.updated", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Schedule {
    pub running: Vec<Running>,
    pub queued: Vec<Queued>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub turn_id: TurnId,
    pub thread_id: ThreadId,
    pub started_at: Time,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    pub turn_id: TurnId,
    pub thread_id: ThreadId,
    /// How many wait before it, all conversations together.
    pub position: usize,
    pub queued_at: Time,
    #[serde(default, skip_serializing_if = "none")]
    pub queue_hold: Option<QueueHold>,
}
