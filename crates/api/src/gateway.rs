//! The gateway of the owner's subscriptions, which can answer for the sign-ins of the agents.

use crate::{
    Audience::Everyone,
    DEVICE, OWNER, Refresh, Time,
    accounts::Window,
    call::{events, methods},
    none,
    rules::given,
    settings::{Settings, SubscriptionProxy},
};
use serde::{Deserialize, Serialize};

methods! {
    Configure = "subscriptionProxy.configure" (ConfigureParams) -> Settings, OWNER;
    /// Turns the one the owner has set up on or off, and nothing else.
    SetEnabled = "subscriptionProxy.setEnabled" (SetEnabledParams) -> Settings, DEVICE;
    Quotas = "subscriptionProxy.quotas" (Refresh) -> Pools, DEVICE;
}

events! {
    PoolsUpdated = "subscriptionProxy.quotasUpdated", |_| Everyone, DEVICE;
}

/// It has no `Debug`: a key is not for a log.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureParams {
    pub subscription_proxy: SubscriptionProxy,
    /// `null` forgets the key, and none at all keeps it.
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub key: Option<Option<String>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SetEnabledParams {
    pub enabled: bool,
}

/// The accounts of the gateway by provider, and how much of its plan each has used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pools {
    pub status: PoolStatus,
    pub providers: Vec<Pool>,
    /// Whether it answers Muse's own program, where it has an account of Meta.
    #[serde(default, skip_serializing_if = "none")]
    pub native_muse: Option<bool>,
    pub updated_at: Option<Time>,
    pub checked_at: Option<Time>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolsUpdated(pub Pools);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PoolStatus {
    Ready,
    /// This gateway never says.
    Unsupported,
    Unavailable,
    /// There is no gateway, or nobody uses it.
    #[default]
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    pub provider_id: String,
    pub name: String,
    pub display: Display,
    pub entries: Vec<PoolEntry>,
}

/// Whether the entries of a pool are its accounts, or a mean of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Display {
    #[default]
    Accounts,
    Average,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolEntry {
    pub id: String,
    pub label: String,
    pub plan: Option<String>,
    pub accounts: u32,
    pub status: EntryStatus,
    pub error: Option<String>,
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub status_reason: Option<Option<String>>,
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub retry_at: Option<Option<String>>,
    pub updated_at: Option<Time>,
    pub windows: Vec<Window>,
    pub credits: Vec<PoolCredit>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryStatus {
    #[default]
    Ready,
    Cooldown,
    Error,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolCredit {
    pub id: String,
    pub label: String,
    pub unit: Option<String>,
    pub remaining: Option<f64>,
    pub limit: Option<f64>,
    pub used: Option<f64>,
    #[serde(default, skip_serializing_if = "none")]
    pub resets_at: Option<Time>,
}
