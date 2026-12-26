//! The browser of an agent: a Chrome on the machine of its conversation, what is done in it and who watches.

mod action;
mod kept;
mod seen;
mod watch;

pub use action::*;
pub use kept::*;
pub use seen::*;
pub use watch::*;

use crate::{
    AGENT, Audience, DEVICE, Done, Empty, OWNER, ThreadId,
    call::{events, methods},
    is_false, none,
    rules::some,
    threads::ThreadParams,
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
    Status = "browser.remoteStatus" (ThreadParams) -> Tabs, DEVICE;
    /// The socket the pictures of a tab come on.
    Stream = "browser.remoteStream" (StreamParams) -> StreamPath, DEVICE;
    /// One picture, for a client that cannot open such a socket.
    Frame = "browser.remoteFrame" (FrameParams) -> FrameAnswer, DEVICE;
    Input = "browser.remoteInput" (InputParams) -> InputAnswer, DEVICE;
    /// The text a person selected in the page, for their clipboard.
    Selection = "browser.remoteSelection" (SelectionParams) -> SelectionAnswer, DEVICE;
    /// The client shows a tab in a way of its own, which keeps it awake.
    Watch = "browser.remoteWatch" (WatchParams) -> Done, OWNER;
    /// Refuses the passkey a page waits for, as closing its dialog would.
    PasskeyCancel = "browser.remotePasskeyCancel" (PasskeyCancelParams) -> Done, DEVICE;
    /// Copies the sign-ins of a profile of the desktop app into the one of this machine.
    ImportCookies = "browser.importCookies" (ImportCookiesParams) -> Imported, OWNER;
    /// The desktop app of this machine shows the tabs in its own window from now on, for as long as it is connected.
    HostAttach = "browser.hostAttach" (Empty) -> Done, OWNER;
    HostDetach = "browser.hostDetach" (Empty) -> Done, OWNER;
    /// What the views of that app say, in order.
    HostReply = "browser.hostReply" (HostReplyParams) -> Done, OWNER;
}

events! {
    Changed = "browser.remoteChanged", |event| Audience::Watchers(event.thread_id), DEVICE;
    /// For the views of the desktop app that shows the tabs, and no other client.
    HostMessage = "browser.hostMessage", |_| Audience::Everyone, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandParams {
    pub thread_id: ThreadId,
    /// The active one when it is absent.
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    /// The script whose step this is, which goes on in the tab of its last one.
    #[serde(default, skip_serializing_if = "none")]
    pub script: Option<String>,
    pub action: Action,
    #[serde(default, skip_serializing_if = "none")]
    pub boiteos: Option<BoiteosThread>,
}

/// Where an agent runs on BoiteOS, as its variables name it. It counts from an agent only: `localhost` is the network
/// of that thread in the browser of its conversation from then on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoiteosThread {
    pub thread: String,
    pub project: String,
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
    #[serde(default, deserialize_with = "some", skip_serializing_if = "none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "none")]
    pub screenshot: Option<Screenshot>,
    #[serde(default, skip_serializing_if = "none")]
    pub recording: Option<Recording>,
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
    /// The view of the desktop app that shows it.
    #[serde(default, skip_serializing_if = "none")]
    pub view: Option<String>,
    /// What was given up in it and may still change its page.
    #[serde(default, skip_serializing_if = "none")]
    pub stuck: Option<Stuck>,
    #[serde(default, skip_serializing_if = "none")]
    pub health: Option<Health>,
    /// The passkey its page waits for, the oldest of them.
    #[serde(default, skip_serializing_if = "none")]
    pub passkey: Option<PasskeyRequest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stuck {
    pub action: String,
    pub since: i64,
}

/// What the other commands of a conversation wait behind.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocking {
    pub action: String,
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    pub step: Step,
    pub started_at: i64,
    pub step_started_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// The browser of its profile starts.
    Start,
    /// A new tab is made.
    Attach,
    Wake,
    Act,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyCancelParams {
    pub thread_id: ThreadId,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostReplyParams {
    pub profile: String,
    pub messages: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostMessage {
    pub profile: String,
    pub message: String,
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
