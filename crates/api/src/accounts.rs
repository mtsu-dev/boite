//! Accounts: the logins of each provider.

use crate::{
    AccountId,
    Audience::Everyone,
    DEVICE, Empty, Time,
    call::{events, methods},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: AccountId,
    pub provider_id: String,
    pub label: String,
    /// The folder its credentials live in, `null` for the agent's own default.
    pub isolation_dir: Option<String>,
    pub status: AccountStatus,
    /// Who it is signed in as.
    pub identity: Option<String>,
    pub created_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountStatus {
    Unknown,
    Ok,
    Unauthenticated,
    Error,
}

/// How much of its plan an account has used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub windows: Vec<Window>,
}

/// A part of the plan that comes back at some moment: five hours, a week.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: String,
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Option<Time>,
}

methods! {
    List = "accounts.list" (Empty) -> Vec<Account>, DEVICE;
}

events! {
    Updated = "accounts.updated", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Account);
