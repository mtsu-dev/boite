//! A question asked beside a conversation, which its agent never hears of.

use crate::{
    Audience::Watchers,
    DEVICE, Done, Json, ThreadId,
    call::{events, methods},
    threads::Thread,
};
use serde::{Deserialize, Serialize};

methods! {
    /// Answered by [`AsideAnswered`], under the name the caller gave it.
    AskAside = "threads.btw" (AskAsideParams) -> AsideAsked, DEVICE;
    CancelAside = "threads.btw.cancel" (AsideParams) -> Done, DEVICE;
    /// Goes on from the question and its answer, in a conversation of their own.
    ForkAside = "threads.btw.fork" (AsideParams) -> Json<Thread>, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskAsideParams {
    pub thread_id: ThreadId,
    pub question: String,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsideAsked {
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsideParams {
    pub thread_id: ThreadId,
    pub request_id: String,
}

events! {
    AsideAnswered = "thread.btw", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsideAnswered {
    pub thread_id: ThreadId,
    pub request_id: String,
    pub answer: Option<String>,
    pub error: Option<String>,
}
