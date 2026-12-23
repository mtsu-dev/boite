//! The next Boite of this machine: what is offered, and how far bringing it is.

use crate::{
    Audience::Everyone,
    Done, Empty, OWNER, Refresh, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};

methods! {
    Get = "core.updateStatus" (Refresh) -> Status, OWNER;
    /// Brings the release that the owner was shown, or a newer one that the channel has since, and goes on as that one.
    Install = "core.updateInstall" (InstallParams) -> Status, OWNER;
    Cancel = "core.updateCancel" (Empty) -> Status, OWNER;
    /// Answers with what the other channel offers.
    Follow = "core.updateChannel" (FollowParams) -> Status, OWNER;
    /// The agents, and Boite itself.
    Everything = "core.updateEverything" (EverythingParams) -> Started, OWNER;
    /// What the desktop app of this machine updates itself with, as its own window tells it.
    Report = "core.desktopUpdateReport" (ReportParams) -> Done, OWNER;
    /// `None` when that window is not open.
    GetApp = "core.desktopUpdateStatus" (Empty) -> Option<AppStatus>, OWNER;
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
    /// The version that the desktop app of this machine offers.
    #[serde(default)]
    pub app: Option<String>,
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
    /// This one does, in its folder on a server.
    Systemd,
    /// The Boite Server app of a phone, which this one asks.
    Android,
    /// Whoever pulls the image.
    Docker,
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
    /// When it left Nightly by itself, for good.
    pub moved_to_release: Option<Moved>,
    /// The same, while it still is the nightly that it left with.
    pub pending_move: Option<PendingMove>,
    #[serde(default, skip_serializing_if = "none")]
    pub blocked: Option<Blocked>,
    pub published_at: Option<String>,
    pub checked_at: Option<Time>,
    /// Bytes of the download.
    pub received: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

/// A Boite followed Nightly though its owner never said so.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub at: String,
    /// The nightly it was.
    pub from: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingMove {
    #[serde(flatten)]
    pub moved: Moved,
    pub install: MoveInstall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MoveInstall {
    /// The release that is offered installs by itself.
    Auto,
    /// An administrator leaves that to the owner.
    Held,
    /// No release that can follow is out.
    Waits,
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
    pub app: Option<AppStatus>,
    /// Why its window was not asked.
    pub app_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotStarted {
    pub provider_id: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppPhase {
    Idle,
    Checking,
    Current,
    Available,
    Downloading,
    Ready,
    Waiting,
    Installing,
    Error,
}

/// What the desktop app says of its own next release.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub phase: AppPhase,
    pub current_version: String,
    pub version: Option<String>,
    pub channel: Channel,
    pub received: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

/// An [`AppStatus`], which the core reads itself to say what is wrong with it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportParams {
    pub status: serde_json::Value,
}

events! {
    Changed = "core.updateChanged", |_| Everyone, OWNER;
    AppChanged = "core.desktopUpdateChanged", |_| Everyone, OWNER;
    /// Only the window of this machine hears it.
    AppWanted = "ui.appUpdate", |_| Everyone, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changed(pub Status);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppChanged {
    pub status: Option<AppStatus>,
}

/// Another machine of the owner asks for that release.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppWanted {
    pub version: String,
}

// For the callers that have not moved yet.
pub type StatusParams = Refresh;
