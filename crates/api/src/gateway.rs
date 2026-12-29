//! The gateway of the owner's subscriptions, which can answer for the sign-ins of the agents.

use crate::{
    AccountId,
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
    /// The logo that a pool names. The lists come at each reading, and carry no image.
    Logo = "subscriptionProxy.logo" (LogoParams) -> LogoImage, DEVICE;
    /// The logins and keys of this machine that Douane could take, without their values.
    MovePlan = "subscriptionProxy.movePlan" (PlanParams) -> Plan, OWNER;
    /// Gives it those that are named.
    Move = "subscriptionProxy.move" (MoveParams) -> Moved, OWNER;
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

/// A group of accounts, under the name and the logo that the gateway gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    pub provider_id: String,
    pub name: String,
    /// What [`Logo`] answers to. It is made of the image itself: another image has another.
    #[serde(default, skip_serializing_if = "none")]
    pub logo: Option<String>,
    pub display: Display,
    pub entries: Vec<PoolEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogoParams {
    pub version: String,
}

/// An image as an address a client shows, and the one for a light theme when it is another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoImage {
    pub dark: String,
    #[serde(default, skip_serializing_if = "none")]
    pub light: Option<String>,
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

/// Which Douane: the one of the settings, or the one a plugin runs here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Whose {
    #[default]
    Proxy,
    Plugin,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct PlanParams {
    #[serde(default)]
    pub target: Whose,
}

/// It has no `Debug`: a token is not for a log.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveParams {
    pub ids: Vec<String>,
    /// What the management of Douane asks for. Absent keeps the one that is saved, and `null` forgets it.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub management_token: Option<Option<String>>,
    #[serde(default)]
    pub target: Whose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Login,
    Copilot,
    Endpoint,
    OpencodeGo,
}

/// Why one cannot move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    SignedOut,
    Unreadable,
    /// OpenCode knows no address for it.
    NoAddress,
    /// It does not speak as OpenAI does.
    OtherApi,
    /// Douane takes no such sign-in.
    OtherSignIn,
    /// Another address is served under its name there.
    RouteTaken,
}

/// A provider of OpenCode: its id, and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub account_id: AccountId,
    pub provider_id: String,
    pub kind: ItemKind,
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub base_url: Option<String>,
    pub movable: bool,
    pub reason: Option<Reason>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Where the Douane is, when there is one.
    pub origin: Option<String>,
    /// Whether a token for its management is saved.
    pub management_token: bool,
    pub items: Vec<Item>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Handed {
    Moved,
    /// Douane had it already.
    Present,
    Refused,
    /// It is not on this machine any more.
    Missing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Outcome {
    pub id: String,
    pub outcome: Handed,
    pub reason: Option<Reason>,
    /// What Douane says of it.
    pub message: Option<String>,
}

impl Outcome {
    pub fn of(id: &str, outcome: Handed) -> Self {
        Self { id: id.into(), outcome, reason: None, message: None }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Moved {
    pub outcomes: Vec<Outcome>,
}
