//! The first exchange of a connection: who calls, and which core answers.

use crate::{AGENT, DEVICE, ThreadId, Time, call::methods, none};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

methods! {
    /// The first thing a client says. The same call later only asks whether the core is there.
    Greet = "hello" (Hello) -> Welcome, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    #[serde(default)]
    pub token: Option<String>,
    pub protocol_version: u32,
    pub client: Named,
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
}

/// Who the core takes the client for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Principal {
    Owner,
    /// A paired device.
    Session,
    Agent,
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
