//! The Boites of other people, linked to this one: what each may reach, and what their owners write to each other.

use crate::{
    Audience::Everyone,
    Done, Empty, OWNER, Time,
    call::{events, methods},
    is_false, none,
    rules::MachineId,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many messages of one contact wait to be read before it is asked to stop.
pub const UNREAD: u32 = 2000;
/// How many messages a client may ask the fate of at once.
pub const PENDING: usize = 2000;
/// The longest message, in characters.
pub const LONGEST: usize = 4000;

methods! {
    Get = "contacts.get" (Empty) -> State, OWNER;
    /// A link that lets one person in, once, within a day.
    Invite = "contacts.invite" (InviteParams) -> Invitation, OWNER;
    /// The links that nobody used are worth nothing any more.
    CancelInvites = "contacts.cancelInvites" (Empty) -> Cancelled, OWNER;
    /// Goes in with the link of somebody else.
    Join = "contacts.join" (JoinParams) -> Contact, OWNER;
    /// Names a contact, trusts it, or says where it answers now.
    Update = "contacts.update" (UpdateParams) -> Contact, OWNER;
    /// Forgets a contact, and all it could reach.
    Remove = "contacts.remove" (ContactParams) -> Done, OWNER;
    Configure = "contacts.settings" (SettingsParams) -> Settings, OWNER;
    /// What this owner and that of a contact wrote to each other.
    History = "contacts.history" (HistoryParams) -> Page, OWNER;
    Say = "contacts.message" (SayParams) -> Message, OWNER;
    MarkRead = "contacts.read" (ReadParams) -> Done, OWNER;
    /// Takes back a message that did not leave yet.
    CancelMessage = "contacts.cancelMessage" (CancelParams) -> Taken, OWNER;
}

events! {
    /// Something that [`Get`] or [`History`] tells is not what it was.
    Updated = "contacts.updated", |_| Everyone, OWNER;
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Updated {}

/// What the program of a contact can do, by name, with the version of each that it speaks. Said by that program itself.
pub type Capabilities = BTreeMap<String, u32>;

/// Another person's Boite. It sees nothing of this one but what its owner opened to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Contact {
    pub core_id: String,
    /// What this owner calls it: at first what its machine calls itself.
    pub name: String,
    pub machine: String,
    /// Eight words made of both keys, the same on both sides, that two people can read to each other.
    pub fingerprint: String,
    pub role: Role,
    /// Where a [guest](Role::Guest) finds it.
    #[serde(skip_serializing_if = "none")]
    pub url: Option<String>,
    /// What it asks for needs no word of the owner, except to open a project.
    pub trusted: bool,
    pub grants: Vec<Grant>,
    pub offers: Vec<Offer>,
    pub link: Link,
    pub last_seen_at: Option<Time>,
    pub added_at: Time,
    #[serde(skip_serializing_if = "none")]
    pub capabilities: Option<Capabilities>,
    /// The mochi that answers for it there.
    #[serde(skip_serializing_if = "none")]
    pub bot: Option<Bot>,
    /// The name of its group, when it speaks for several machines.
    #[serde(skip_serializing_if = "none")]
    pub group: Option<String>,
    /// It came by the local network and is reached there only.
    #[serde(skip_serializing_if = "is_false")]
    pub lan: bool,
    /// The machine of this owner's group that is linked to it, when this one is not.
    #[serde(skip_serializing_if = "none")]
    pub held_by: Option<String>,
    /// The last thing said in the private messages.
    #[serde(skip_serializing_if = "none")]
    pub latest: Option<Latest>,
}

/// Which of the two waits for the other to call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// This one is called.
    #[default]
    Host,
    /// This one calls.
    Guest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    Connected,
    Connecting,
    #[default]
    Offline,
}

/// A project that is open to a contact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub project_id: String,
    /// Its agents read what was said in it, and not only who is there.
    pub read_threads: bool,
    pub granted_at: Time,
    /// The machine of the group that has the project, when this one has not, and what it is called there.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
}

/// A project that a contact opened to this Boite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub project_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "none")]
    pub shared_project: Option<SharedProject>,
}

/// A project, by whose it is and where it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedProject {
    pub owner_core_id: String,
    pub core_id: String,
    pub project_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bot {
    pub thread_id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Latest {
    pub text: String,
    pub at: Time,
    pub unread: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InviteParams {
    /// Shares this machine in Tailscale too. Without it, whoever is invited reaches it there already.
    #[serde(skip_serializing_if = "none")]
    pub share: Option<bool>,
    /// They come from another network, through the internet.
    pub internet: bool,
    /// They are on the same local network.
    pub lan: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    /// Whoever holds it can come in: it is sent as a password is.
    pub link: String,
    pub expires_at: Time,
    pub share: Share,
    pub via: Via,
}

/// What became of sharing the machine in Tailscale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Share {
    Created {
        url: String,
    },
    /// The owner has to do it.
    Manual {
        reason: String,
    },
    /// Nothing had to be shared.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Tailnet,
    Internet,
    Lan,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Cancelled {
    pub cancelled: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JoinParams {
    pub link: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactParams {
    pub core_id: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateParams {
    pub core_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub trusted: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The least capable model that writes to a contact, or is heard from one: 1 for the best, 3 for the small ones.
    pub min_tier: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self { min_tier: 1 }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SettingsParams {
    pub settings: Settings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    #[serde(rename = "self")]
    pub own: Own,
    pub contacts: Vec<Contact>,
    /// What agents ask of each other's owners.
    pub requests: Vec<crate::Json<serde_json::Value>>,
    pub settings: Settings,
    pub tailscale: Tailscale,
    /// The links that somebody may still come in with.
    pub invitations: usize,
    /// This core makes links for another network.
    pub internet: bool,
    pub lan: Lan,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Own {
    pub core_id: MachineId,
    pub machine: String,
}

/// What Tailscale does for the contacts of this machine.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tailscale {
    /// The name of this machine there.
    pub fqdn: Option<String>,
    /// There is a key, so a link comes with its share. The key itself never leaves this core.
    pub api_key: bool,
    pub policy: Reachable,
    /// What to add to the rules of the tailnet when it is [open](Reachable::Open).
    #[serde(default, skip_serializing_if = "none")]
    pub policy_fix: Option<String>,
}

/// What somebody this machine is shared with reaches of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reachable {
    /// Boite.
    Restricted,
    /// More than Boite.
    Open,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lan {
    pub url: Option<String>,
    pub blocked: Option<LanBlock>,
}

/// Why nobody can be invited by the local network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanBlock {
    Policy,
    /// This core was told where to listen.
    Bound,
    /// There is no such network.
    None,
    /// The firewall of the system is in the way.
    Firewall,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// Whether the mochi there is spoken to as well. Without it, it is between the two owners alone.
    #[serde(default, skip_serializing_if = "none")]
    pub chat: Option<Chat>,
    pub seq: i64,
    pub id: String,
    pub direction: Direction,
    pub text: String,
    pub at: Time,
    pub status: Status,
    #[serde(default, skip_serializing_if = "is_false")]
    pub inbox_full: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chat {
    /// Every mochi of both sides may read it.
    Human,
    /// The mochi of the other side is asked to answer.
    Mention,
    /// A mochi wrote it.
    Operator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    In,
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pending,
    /// It left, and the other side may have it.
    Sending,
    Delivered,
    Rejected,
    Cancelled,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryParams {
    pub core_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<i64>,
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<i64>,
    /// Messages of this side whose fate the client does not know yet. With `after` only.
    #[serde(default, skip_serializing_if = "none")]
    pub pending: Option<Vec<i64>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub messages: Vec<Message>,
    pub more: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub updates: Option<Vec<Fate>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fate {
    pub seq: i64,
    pub status: Status,
    #[serde(default, skip_serializing_if = "is_false")]
    pub inbox_full: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SayParams {
    pub core_id: String,
    /// A repeated one makes no second message.
    pub request_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub chat: Option<Chat>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    pub core_id: String,
    /// The last message that was read.
    pub through: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    pub core_id: String,
    pub request_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Taken {
    pub cancelled: bool,
}
