//! Servers of the Model Context Protocol: a person sets one up once, and every agent has its tools.

use crate::{
    Audience::Everyone,
    ById, Empty, MochiId, OWNER, ProjectId, Removed, Time,
    call::{events, methods},
    none,
    rules::some,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

methods! {
    List = "mcp.list" (Empty) -> Listed, OWNER;
    /// Adds a server, or changes one.
    Save = "mcp.save" (SaveParams) -> Server, OWNER;
    Toggle = "mcp.toggle" (ToggleParams) -> Server, OWNER;
    Remove = "mcp.remove" (ById) -> Removed, OWNER;
    /// Starts it, or reaches it, and asks what it can do.
    Test = "mcp.test" (ById) -> Probe, OWNER;
    /// Every server, as one mochi has it.
    Connectors = "mcp.agent.list" (ConnectorsParams) -> ConnectorsAnswer, OWNER;
    Connect = "mcp.agent.toggle" (ConnectParams) -> Connector, OWNER;
    Standing = "mcp.oauth.status" (ById) -> SignIn, OWNER;
    /// Opens a page where the person signs in.
    Start = "mcp.oauth.start" (StartParams) -> SignIn, OWNER;
    /// The address that page ended on, from another device.
    Complete = "mcp.oauth.complete" (CompleteParams) -> SignIn, OWNER;
    Disconnect = "mcp.oauth.disconnect" (ById) -> SignIn, OWNER;
}

events! {
    Changed = "mcp.changed", |_| Everyone, OWNER;
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Changed {}

pub type Values = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    /// Made from its first name, and kept.
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub way: Way,
    pub enabled: bool,
    pub scope: Scope,
    pub project_ids: Vec<ProjectId>,
    pub env: Values,
    pub headers: Values,
    pub env_keys: Vec<String>,
    pub header_keys: Vec<String>,
    /// The names of what is secret: no answer has the values.
    pub secret_env_keys: Vec<String>,
    pub secret_header_keys: Vec<String>,
    /// The mochis that have it whatever its scope says, or do not have it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<MochiId, bool>,
}

/// How a server is reached.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "lowercase")]
pub enum Way {
    /// A program of this machine, which speaks over its input and output.
    Stdio { command: String, args: Vec<String> },
    Http {
        url: String,
        /// The person signs in there, and nobody pastes a key.
        #[serde(default, skip_serializing_if = "none")]
        oauth: Option<OAuth>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Global,
    Projects,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuth {
    /// What the person registered there for Boite. Boite does that itself where it may.
    #[serde(default, skip_serializing_if = "none")]
    pub client_id: Option<String>,
    /// What to ask for, words with a space between them.
    #[serde(default, skip_serializing_if = "none")]
    pub scope: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listed {
    pub servers: Vec<Server>,
    pub presets: Vec<Preset>,
    /// Whether a key may travel from this client.
    pub encrypted: bool,
    /// The servers whose program is not on this machine.
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<String>,
    pub name: String,
    pub transport: Transport,
    /// These two are of a program, the next two of an address. One that is of the other kind is refused.
    #[serde(default, skip_serializing_if = "none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub oauth: Option<OAuth>,
    /// A change that does not say leaves it as it is.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "some")]
    pub enabled: Option<bool>,
    pub scope: Scope,
    /// As they were given: one that is no project is refused with the others.
    pub project_ids: Vec<String>,
    #[serde(default)]
    pub env: Values,
    #[serde(default)]
    pub headers: Values,
    /// The secrets that change: `None` takes one away.
    #[serde(default)]
    pub secret_env: Patch,
    #[serde(default)]
    pub secret_headers: Patch,
}

pub type Patch = BTreeMap<String, Option<String>>;

/// The kind of a [`Way`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Stdio,
    Http,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToggleParams {
    pub id: String,
    pub enabled: bool,
}

/// A server that many have, with what is left to fill in.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub docs_url: String,
    #[serde(flatten)]
    pub way: Way,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Field {
    pub target: Target,
    pub key: String,
    pub label: String,
    pub required: bool,
    /// What goes in front of a key that was pasted without it.
    #[serde(default, skip_serializing_if = "none")]
    pub prefix: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Arg,
    Env,
    Header,
}

/// What came of a test.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub ok: bool,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub server_name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub server_version: Option<String>,
    pub tools: Vec<Tool>,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub failure: Option<Failure>,
    /// Of an [`HttpStatus`](Failure::HttpStatus).
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub name: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
    /// The server says that it changes nothing.
    #[serde(default)]
    pub read_only: bool,
}

/// Why a server gave no answer, where a client has its own words for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    CommandMissing,
    Timeout,
    /// The program ended before it answered.
    Exited,
    SignIn,
    Unreachable,
    HttpStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorsParams {
    /// Of a mochi. As text, for one that cannot be is answered like one that is not there.
    pub agent_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectorsAnswer {
    pub connectors: Vec<Connector>,
}

/// A server, as a mochi has it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Connector {
    pub server: Server,
    pub on: bool,
    /// What it listed last. `None` until it did.
    pub tools: Option<Vec<Tool>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectParams {
    pub id: String,
    /// As in [`ConnectorsParams`].
    pub agent_id: String,
    pub enabled: bool,
}

/// Where the sign-in of a server stands.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    pub id: String,
    pub state: SignInState,
    /// The page to open.
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    /// Where that page comes back to.
    #[serde(default, skip_serializing_if = "none")]
    pub redirect_uri: Option<String>,
    /// Boite may not register itself there: the person does, for that address.
    #[serde(default, skip_serializing_if = "none")]
    pub needs_client: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub needs_secret: Option<bool>,
    /// The server refused a call for want of a scope, which the next sign-in asks for.
    #[serde(default, skip_serializing_if = "none")]
    pub insufficient_scope: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub expires_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignInState {
    #[default]
    Disconnected,
    Pending,
    Connected,
    /// What it had is not taken any more.
    Reconnect,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartParams {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub client: Option<Client>,
}

/// What a person registered for Boite.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub secret: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompleteParams {
    pub id: String,
    pub callback: String,
}
