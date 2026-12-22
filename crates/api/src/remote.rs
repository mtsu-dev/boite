//! How an agent outside Boite reaches one mochi, over MCP, and how Boite tells it that a reply is there.

use crate::{AGENT, MochiId, OWNER, RemoteId, ThreadId, Time, call::methods, none, rules::given};
use serde::{Deserialize, Serialize};

/// The way of one outside agent to one mochi. What opens it is in none of these records.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    pub id: RemoteId,
    pub revision: u64,
    pub created_at: Time,
    pub updated_at: Time,
    pub agent_id: MochiId,
    /// What the mochi calls it.
    pub name: String,
    pub enabled: bool,
    /// The revision that the last save made. A call or a notice since then moves only `revision`.
    #[serde(default, skip_serializing_if = "none")]
    pub config_revision: Option<u64>,
    /// Below the address of the core.
    pub endpoint_path: String,
    pub notify: Notify,
    pub last_call: Option<Outcome>,
    pub last_notice: Option<Outcome>,
    pub has_token: bool,
}

/// Where a notice goes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notify {
    pub url: Option<String>,
    pub has_header: bool,
    /// One goes out when the mochi has answered.
    pub on_reply: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub at: Time,
    pub outcome: Went,
    /// What the other side answered, or Boite did.
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Went {
    Ok,
    /// Boite turned it away.
    Refused,
    /// It went out and did not arrive.
    Failed,
}

methods! {
    /// Makes one or changes it. A new one answers its token, this one time.
    Save = "agents.remote.save" (SaveParams) -> Saved, OWNER;
    /// Another token. The one before opens nothing from then on.
    Rotate = "agents.remote.rotateToken" (AccessParams) -> Rotated, OWNER;
    Remove = "agents.remote.remove" (AccessParams) -> Removed, OWNER;
    /// Sends a notice that says nothing, once, and answers how it went.
    Try = "agents.remote.testNotice" (AccessParams) -> Tried, OWNER;
    /// A mochi leaves a note for those who reach it.
    Leave = "agents.remote.notice" (LeaveParams) -> Left, AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<RemoteId>,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_revision: Option<u64>,
    pub value: Draft,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub agent_id: MochiId,
    pub name: String,
    pub enabled: bool,
    pub notify_url: Option<String>,
    /// A line such as `Authorization: Bearer abc`. The one before stays when there is no word of it, and goes with null.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub notify_header: Option<Option<String>>,
    pub on_reply: bool,
}

/// Without the header, which is a secret.
impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "the access {} of {}", self.name, self.agent_id)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    pub access: Access,
    #[serde(default, skip_serializing_if = "none")]
    pub token: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessParams {
    pub access_id: RemoteId,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Rotated {
    pub access: Access,
    pub token: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Removed {
    pub removed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tried {
    pub access: Access,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaveParams {
    pub thread_id: ThreadId,
    pub text: String,
    /// One of them, by its name or its id. Else all those that can be told.
    #[serde(default, skip_serializing_if = "none")]
    pub access: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Left {
    pub notices: Vec<Note>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub access_id: RemoteId,
    pub name: String,
    pub cursor: String,
}
