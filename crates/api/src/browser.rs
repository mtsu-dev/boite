//! The browser of an agent: a Chrome on the machine of its conversation, what is done in it and who watches.

mod action;
mod seen;
mod watch;

pub use action::*;
pub use seen::*;
pub use watch::*;

use crate::{
    AGENT, Audience, DEVICE, Done, OWNER, ThreadId,
    call::{events, methods},
    is_false, none,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where a client opens the socket its pictures come on, before the ticket it was given.
pub const STREAM: &str = "/browser-stream/";

/// Why such a socket closed, beside the codes of every connection.
pub mod stream_close {
    pub const TAB_GONE: u16 = 4404;
    pub const REFUSED: u16 = 1008;
}

methods! {
    /// One thing done in the browser of a conversation, or read from it.
    Command = "browser.command" (CommandParams) -> Reply, AGENT;
    Status = "browser.remoteStatus" (StatusParams) -> Tabs, DEVICE;
    /// The socket the pictures of a tab come on.
    Stream = "browser.remoteStream" (StreamParams) -> StreamPath, DEVICE;
    /// One picture, for a client that cannot open such a socket.
    Frame = "browser.remoteFrame" (FrameParams) -> FrameAnswer, DEVICE;
    Input = "browser.remoteInput" (InputParams) -> InputAnswer, DEVICE;
    /// The text a person selected in the page, for their clipboard.
    Selection = "browser.remoteSelection" (SelectionParams) -> SelectionAnswer, DEVICE;
    /// The client shows a tab in a way of its own, which keeps it awake.
    Watch = "browser.remoteWatch" (WatchParams) -> Done, OWNER;
}

events! {
    Changed = "browser.remoteChanged", |event| Audience::Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandParams {
    pub thread_id: ThreadId,
    /// The active one when it is absent.
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    pub action: Action,
}

/// What a command answers. `value` is what each action says it is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "none")]
    pub screenshot: Option<Screenshot>,
    /// Those that began while the command ran.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<Download>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Screenshot {
    /// Always `image/png`.
    pub mime: String,
    pub base64: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusParams {
    pub thread_id: ThreadId,
}

/// The tabs of a conversation, and whether its machine can open one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tabs {
    pub live: bool,
    pub tabs: Vec<Tab>,
    pub available: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub tab_id: String,
    pub url: String,
    pub title: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "none")]
    pub profile_name: Option<String>,
    pub active: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub health: Option<Health>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub loading: bool,
    /// What the server answered with, from 400 on.
    #[serde(default, skip_serializing_if = "none")]
    pub http_error: Option<u16>,
    pub failed_scripts: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
    pub live: bool,
    pub tabs: Vec<Tab>,
    /// The agent asks that the person sees it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub show: bool,
}
