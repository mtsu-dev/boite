//! Accounts: the logins of each provider.

use crate::{
    AccountId,
    Audience::Everyone,
    DEVICE, Done, Empty, OWNER, Time,
    call::{events, methods},
    none,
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
    /// A new name after each sign-in: what a client knew of the account before is no longer so.
    #[serde(default, skip_serializing_if = "none")]
    pub login_revision: Option<String>,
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

/// The plan of one account, and what is known of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub account_id: AccountId,
    pub provider_id: String,
    pub provider_name: String,
    pub label: String,
    pub enabled: bool,
    pub status: QuotaStatus,
    /// The agent said so while it worked: nobody went to ask.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<Observation>,
    pub checked_at: Option<Time>,
    pub error: Option<String>,
    pub windows: Vec<Window>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaStatus {
    Ready,
    /// Not known yet.
    Unavailable,
    /// This agent never says.
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Observation {
    Observation,
}

methods! {
    List = "accounts.list" (Empty) -> Vec<Account>, DEVICE;
    Add = "accounts.add" (AddParams) -> Account, OWNER;
    Rename = "accounts.rename" (RenameParams) -> Account, OWNER;
    Remove = "accounts.remove" (Named) -> Done, OWNER;
    /// How many conversations use it.
    Threads = "accounts.threads" (Named) -> Count, OWNER;
    /// Looks again whether it is signed in.
    Check = "accounts.check" (CheckParams) -> Account, OWNER;
    /// Runs the sign-in of the agent. The rest is told by [`Login`] events.
    SignIn = "accounts.login" (Named) -> Done, OWNER;
    /// A line for the sign-in that runs: the code it asks for, or the address the browser came back to.
    SignInInput = "accounts.loginInput" (InputParams) -> Done, OWNER;
    CancelSignIn = "accounts.loginCancel" (Named) -> Done, OWNER;
    SignIns = "accounts.logins" (Empty) -> Vec<Login>, OWNER;
    Quotas = "quotas.list" (Empty) -> Vec<Quota>, DEVICE;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub account_id: AccountId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddParams {
    pub provider_id: String,
    pub label: String,
    /// The login the agent already uses on this machine, rather than another of its own.
    #[serde(default)]
    pub use_default_location: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameParams {
    pub account_id: AccountId,
    pub label: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckParams {
    pub account_id: AccountId,
    /// Forget that the agent refused it.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputParams {
    pub account_id: AccountId,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub count: u32,
}

events! {
    Updated = "accounts.updated", |_| Everyone, DEVICE;
    Removed = "accounts.removed", |_| Everyone, DEVICE;
    Login = "account.login", |_| Everyone, OWNER;
    QuotasUpdated = "quotas.updated", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Account);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    pub account_id: AccountId,
}

/// A sign-in: how it stands, the last thing it said, and the address the person has to open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    pub account_id: AccountId,
    pub state: LoginState,
    pub output: String,
    pub url: Option<String>,
    pub exit_code: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginState {
    Running,
    Done,
    Failed,
}

/// Every plan, whole each time.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuotasUpdated(pub Vec<Quota>);
