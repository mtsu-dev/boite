//! Phones, browsers and other computers: the link that lets one in, the session it becomes, and the ways it reaches
//! this machine.

use crate::{
    Audience::Everyone,
    DEVICE, Done, Empty, OWNER, SessionId, ThreadId, Time,
    call::{events, methods},
    is_false, none,
};
use serde::{Deserialize, Serialize};

methods! {
    /// A link that lets one device in, once.
    Pair = "pairing.grant" (PairParams) -> Link, OWNER;
    /// Who was let in. A device sees only itself.
    List = "sessions.list" (Empty) -> Vec<Session>, DEVICE;
    Revoke = "sessions.revoke" (RevokeParams) -> Done, OWNER;
    /// Which conversation a client shows, and whether somebody is there to look at it.
    Focus = "threads.focus" (FocusParams) -> Done, DEVICE;
    TailnetStatus = "tailscale.status" (Empty) -> Tailnet, OWNER;
    /// Serves this core over HTTPS on the name this machine has in its tailnet, and makes that its public address.
    TailnetEnable = "tailscale.enable" (EnableParams) -> Tailnet, OWNER;
    TailnetDisable = "tailscale.disable" (Empty) -> Tailnet, OWNER;
    /// Whether the firewall of the system lets other machines reach this core.
    FirewallStatus = "firewall.status" (Empty) -> Firewall, OWNER;
    /// Has it do so on private networks, after the system asked the person.
    FirewallAllow = "firewall.allow" (Empty) -> Firewall, OWNER;
}

events! {
    SessionsUpdated = "sessions.updated", |_| Everyone, DEVICE;
    NetworkChanged = "network.changed", |_| Everyone, OWNER;
}

/// What a link makes of whoever opens it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// A phone or a browser: a guest, held to the methods marked [`DEVICE`](crate::DEVICE).
    #[default]
    Device,
    /// Another computer of the owner, who may do everything from there too.
    Owner,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct PairParams {
    #[serde(default)]
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub url: String,
    pub grant: String,
    pub role: Role,
    pub expires_at: Time,
}

/// A device that was let in.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: SessionId,
    pub client: Program,
    pub role: Role,
    pub created_at: Time,
    pub last_seen_at: Time,
    /// Whether it is the one that asks.
    pub current: bool,
    /// Whether its key was given on the word of another machine of the group.
    #[serde(default, skip_serializing_if = "is_false")]
    pub group: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeParams {
    pub session_id: SessionId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsUpdated {
    pub session_id: SessionId,
    pub state: SessionState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Created,
    Revoked,
}

/// The addresses of this machine are not what they were: what could not be reached may be now.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NetworkChanged {
    pub addresses: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusParams {
    pub thread_id: Option<ThreadId>,
    /// Whether the page is in front, on a screen that is on. True for a few seconds, then it has to be said again.
    #[serde(default)]
    pub attentive: bool,
    /// Milliseconds since a hand touched it.
    #[serde(default, skip_serializing_if = "none")]
    pub idle_ms: Option<f64>,
    /// The conversations with something written there and not sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected_thread_ids: Vec<String>,
    /// It cannot say which they are: any of them may be one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protect_all_threads: bool,
}

/// Where Tailscale stands on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TailnetState {
    /// This machine does not have it.
    Missing,
    Stopped,
    NeedsLogin,
    /// The tailnet gives its machines no certificate.
    HttpsDisabled,
    /// Ready, and nothing is served.
    Off,
    /// It leads to this core.
    On,
    /// It already leads to something else.
    Conflict,
    /// Its answer makes no sense.
    Error,
}

/// Why Tailscale refused. What it printed stays here, for it can hold a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TailnetProblem {
    NotLoggedIn,
    PermissionDenied,
    Timeout,
    ServeConsent,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tailnet {
    pub state: TailnetState,
    pub dns_name: Option<String>,
    pub url: Option<String>,
    /// What the address leads to now.
    pub served_target: Option<String>,
    /// What it should lead to.
    pub target: String,
    pub public_url_matches: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub detail: Option<TailnetProblem>,
    /// A page of Tailscale where a person can fix it.
    #[serde(default, skip_serializing_if = "none")]
    pub action_url: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct EnableParams {
    /// Takes the address from what it leads to now.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Firewall {
    pub state: FirewallState,
    /// Of what kind the networks are that this machine is on. That of Tailscale is left out: it lets itself in.
    pub networks: Vec<Network>,
    pub allowed: Vec<Network>,
    pub blocked: Vec<Network>,
    #[serde(default, skip_serializing_if = "none")]
    pub detail: Option<FirewallTrouble>,
}

/// Only private networks count: Boite opens on no other.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FirewallState {
    /// This system has none that Boite looks at.
    Unsupported,
    Ready,
    /// No rule says anything yet.
    Unset,
    Blocked,
    /// No network here is private.
    Public,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    Public,
    Private,
    Domain,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FirewallTrouble {
    /// Nobody gave the rights that the system asked for.
    Cancelled,
    Timeout,
    Unknown,
}
