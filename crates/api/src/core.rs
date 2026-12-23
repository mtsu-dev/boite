//! The first exchange of a connection: who calls, and which core answers.

use crate::{AGENT, DEVICE, Done, Empty, OWNER, SessionId, ThreadId, Time, call::methods, none};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

methods! {
    /// The first thing a client says. The same call later only asks whether the core is there.
    Greet = "hello" (Hello) -> Welcome, DEVICE | AGENT;
    /// Ends the core and its agents.
    Shutdown = "core.shutdown" (Empty) -> Done, OWNER;
    /// Ends the core alone. The next one finds the agents where this one left them.
    Restart = "core.restart" (Empty) -> Done, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    #[serde(default, skip_serializing_if = "none")]
    pub token: Option<String>,
    /// What a pairing link holds, instead of a token.
    #[serde(default, skip_serializing_if = "none")]
    pub grant: Option<String>,
    /// A secret of the client that comes with a grant: whoever repeats it is the same client, whose answer got lost.
    #[serde(default, skip_serializing_if = "none")]
    pub nonce: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub device: Option<DeviceHello>,
    /// What another machine of the group [gave](crate::group::GetTicket) for this one.
    #[serde(default, skip_serializing_if = "none")]
    pub ticket: Option<String>,
    #[serde(default)]
    pub protocol_version: u32,
    #[serde(default)]
    pub client: Named,
    /// The events this client understands that an older one does not. A name nobody knows says nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepts: Vec<String>,
}

/// A device that has a key of its own, Ed25519, rather than a token: it signs, and nothing it sends is worth stealing.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum DeviceHello {
    /// Comes with a grant, which it signs.
    Offer { public_key: String, name: String, sig: String },
    /// Is known already. `id` is the SHA-256 of its key.
    Proof { id: String, at: Time, nonce: String, sig: String },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "none")]
    pub device: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Welcome {
    pub core: CoreInfo,
    pub principal: Principal,
    /// The conversation of an agent.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    /// What a grant became, for a client without a key of its own.
    #[serde(default, skip_serializing_if = "none")]
    pub session: Option<Credential>,
    /// What a grant became, for a device with one: its id.
    #[serde(default, skip_serializing_if = "none")]
    pub device: Option<String>,
}

/// The token a client says hello with from now on. It is told once.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Credential {
    pub id: SessionId,
    pub token: String,
}

/// Who the core takes the client for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Principal {
    Owner,
    /// A paired device.
    Session,
    Agent,
    Plugin,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInfo {
    pub version: String,
    pub protocol_version: u32,
    /// What this core does that an older one did not. A client leaves out what is absent.
    pub features: Map<String, Value>,
    pub core_id: String,
    pub hostname: String,
    pub os: String,
    pub channel: String,
    pub pid: u32,
    pub started_at: Time,
    pub now: Time,
    pub endpoint: Endpoint,
    pub data_dir: String,
    pub trace: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}
