//! How the programs of a plugin do.

use crate::Time;
use serde::{Deserialize, Serialize};

/// How its app or its service is doing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub kind: AppKind,
    pub enabled: bool,
    pub autostart: bool,
    pub status: AppStatus,
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub started_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppKind {
    /// Needs a screen.
    Desktop,
    Service,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppStatus {
    #[default]
    Stopped,
    Starting,
    Running,
    /// It failed too often to be started again by itself.
    Crashed,
    /// This machine has no screen for it.
    Unavailable,
}

/// How the gateway it brings is doing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayState {
    pub enabled: bool,
    pub autostart: bool,
    pub status: GatewayStatus,
    pub port: u16,
    pub version: Option<String>,
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub started_at: Option<Time>,
    /// Where it keeps its logins.
    pub data_dir: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GatewayStatus {
    #[default]
    Stopped,
    Starting,
    Running,
    /// A newer version waits for the requests under way.
    Updating,
    Crashed,
}
