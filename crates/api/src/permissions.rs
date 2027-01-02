//! Permissions: an agent asks before it acts.

use crate::{
    Audience::Watchers,
    DEVICE, Done, RequestId, ThreadId, Time, TurnId,
    call::{events, methods},
    messages::Decision,
    none,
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
    /// The one that the same tool may be allowed in for good.
    #[serde(default, skip_serializing_if = "none")]
    pub folder: Option<String>,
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
    /// Allows it for the rest of the conversation too, as far as `scope` says.
    #[serde(default)]
    pub always: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub scope: Option<Scope>,
}

/// The very same call, or the tool in the folder of the request.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    Call,
    Folder,
}

events! {
    Requested = "permission.requested", |event| Watchers(event.0.thread_id), DEVICE;
    Resolved = "permission.resolved", |event| Watchers(event.thread_id), DEVICE;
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
    /// The command decided it with nobody at a terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_script: Option<bool>,
}
