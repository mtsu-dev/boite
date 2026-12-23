//! Permissions: an agent asks before it acts.

use crate::{
    Audience::Everyone,
    DEVICE, Done, RequestId, ThreadId, Time, TurnId,
    call::{events, methods},
    messages::Decision,
    threads::AboutParams,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A call an agent waits to make.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permission {
    pub id: RequestId,
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub tool_name: String,
    pub input: Value,
    pub description: Option<String>,
    pub created_at: Time,
}

methods! {
    List = "permissions.list" (AboutParams) -> Vec<Permission>, DEVICE;
    Answer = "permissions.answer" (AnswerParams) -> Done, DEVICE;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    pub request_id: RequestId,
    pub decision: Decision,
    /// Answers the same call the same way for the rest of the conversation.
    #[serde(default)]
    pub always: bool,
}

events! {
    Requested = "permission.requested", |_| Everyone, DEVICE;
    Resolved = "permission.resolved", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Requested(pub Permission);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub request_id: RequestId,
    pub thread_id: ThreadId,
    pub decision: Decision,
    /// Nobody answered it: its turn ended first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unanswered: Option<bool>,
}
