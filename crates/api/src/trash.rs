//! Conversations a person deleted, which come back until they are gone for good.

use crate::{
    Audience::Everyone,
    DEVICE, Empty, Json, OWNER, Time,
    call::{events, methods},
    threads::{Thread, ThreadParams},
};
use serde::{Deserialize, Serialize};

methods! {
    /// The last one first.
    Deleted = "threads.deleted" (Empty) -> Json<Vec<DeletedThread>>, OWNER;
    /// Brings a conversation back with those it had started, each as it was.
    Restore = "threads.restore" (ThreadParams) -> Json<Thread>, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedThread {
    #[serde(flatten, deserialize_with = "crate::apart")]
    pub thread: Thread,
    pub deleted_at: Time,
    /// When it is erased for good, unless it never is.
    #[serde(default)]
    pub erased_at: Option<Time>,
}

events! {
    DeletionsUpdated = "thread.deletionsUpdated", |_| Everyone, OWNER;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DeletionsUpdated {}
