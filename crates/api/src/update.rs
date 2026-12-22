//! The next Boite of this machine: what is offered, and how far bringing it is.

use crate::{
    Audience::Everyone,
    Empty, OWNER, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};

methods! {
    Get = "core.updateStatus" (StatusParams) -> Status, OWNER;
    /// Brings the release that the owner was shown, or a newer one that the channel has since, and goes on as that one.
    Install = "core.updateInstall" (InstallParams) -> Status, OWNER;
    Cancel = "core.updateCancel" (Empty) -> Status, OWNER;
    /// Answers with what the other channel offers.
    Follow = "core.updateChannel" (FollowParams) -> Status, OWNER;
    /// The agents, and Boite itself.
    Everything = "core.updateEverything" (EverythingParams) -> Started, OWNER;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StatusParams {
    /// Look now, and answer with what that finds.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallParams {
    pub version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FollowParams {
    pub channel: Channel,
    /// The owner knows what a nightly is.
    #[serde(default)]
    pub consent: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EverythingParams {
    pub agents: Vec<String>,
    /// The version of Boite that the owner was shown.
    pub server: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Nightly,
}

/// Who brings the next Boite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// This one does, whatever starts it: clients know that by the first name it had.
    Systemd,
    /// Whoever put it there.
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Idle,
    Checking,
    Current,
    Available,
    /// It cannot read the journal of this one.
    Blocked,
    Downloading,
    /// For what the machine is at.
    Waiting,
    Installing,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub mode: Mode,
    pub phase: Phase,
    pub current_version: String,
    /// What is offered.
    pub version: Option<String>,
    pub channel: Channel,
    pub chooses_channel: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub blocked: Option<Blocked>,
    pub published_at: Option<String>,
    pub checked_at: Option<Time>,
    /// Bytes of the download.
    pub received: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

/// The journal that a release reads, and the one there is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Blocked {
    pub schema: usize,
    pub data: usize,
}

/// What an update of everything began.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub agents: Vec<String>,
    pub failed: Vec<NotStarted>,
    pub server: Status,
    pub server_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotStarted {
    pub provider_id: String,
    pub message: String,
}

events! {
    Changed = "core.updateChanged", |_| Everyone, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changed(pub Status);
