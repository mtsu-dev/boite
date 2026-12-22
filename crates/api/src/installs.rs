//! The programs of the agents: the releases Boite installs itself, and what is newer than what this machine has.

use crate::{
    Audience::Everyone,
    DEVICE, OWNER, ThreadId, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};

methods! {
    /// Downloads the release that the agent's file names, and uses it from then on.
    Install = "providers.install" (Named) -> InstallState, OWNER;
    Cancel = "providers.installCancel" (CancelParams) -> InstallState, OWNER;
    Uninstall = "providers.uninstall" (Named) -> InstallState, OWNER;
    /// What the last check found.
    Updates = "providers.updates" (UpdatesParams) -> Vec<AgentUpdate>, OWNER;
    Update = "providers.update" (Named) -> AgentUpdate, OWNER;
    /// Says no to one version. A later one is offered again.
    Skip = "providers.updateSkip" (SkipParams) -> AgentUpdate, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub provider_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    pub provider_id: String,
    pub operation_id: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdatesParams {
    /// Check now, and answer with what that finds.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipParams {
    pub provider_id: String,
    /// `None` takes the no back.
    pub version: Option<String>,
}

/// How far the release is that Boite installs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum InstallState {
    Absent {
        version: String,
        archive_bytes: u64,
    },
    Downloading {
        version: String,
        received_bytes: u64,
        total_bytes: u64,
        operation_id: String,
    },
    Verifying {
        version: String,
        operation_id: String,
    },
    Extracting {
        version: String,
        operation_id: String,
    },
    /// `available` is what installing again would bring: the same version when nothing is newer.
    Installed {
        version: String,
        installed_at: Time,
        available: String,
    },
    Failed {
        version: String,
        message: String,
    },
}

/// Where the program of an agent stands against its newest release.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdate {
    pub provider_id: String,
    pub name: String,
    pub route: Route,
    pub current: Option<String>,
    pub latest: Option<String>,
    /// There is something newer, nobody said no to it, and nothing is being done about it.
    pub pending: bool,
    pub skipped: Option<String>,
    pub state: UpdateState,
    /// Why it failed.
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub failed_phase: Option<Phase>,
    pub checked_at: Option<Time>,
    /// The conversations an update waits for, and how many they are.
    #[serde(default, skip_serializing_if = "none")]
    pub waiting_for: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub waiting_thread_ids: Option<Vec<ThreadId>>,
}

/// Whose program it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    /// A release that Boite installed.
    Managed,
    /// The person's own.
    #[serde(rename = "self")]
    Own,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateState {
    Idle,
    Checking,
    Updating,
    Failed,
}

/// What failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Check,
    Install,
}

events! {
    Progress = "providers.installProgress", |_| Everyone, DEVICE;
    UpdatesChanged = "providers.updatesChanged", |_| Everyone, OWNER;
    CatalogsDropped = "providers.catalogsDropped", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub provider_id: String,
    #[serde(flatten)]
    pub state: InstallState,
}

/// All of them, whenever one changed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdatesChanged(pub Vec<AgentUpdate>);

/// The agents whose lists of models are of another release, and are asked for again.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogsDropped {
    pub provider_ids: Vec<String>,
}
