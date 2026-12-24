//! The Boites of other people, linked to this one: what each may reach, and what their owners write to each other.

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, Done, Empty, OWNER, Time,
    call::{events, methods},
    is_false,
    letters::Letter,
    none,
    questions::AskAnswer,
    rules::MachineId,
    threads::ThreadParams,
};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::Value;
use std::collections::BTreeMap;

mod messages;
mod operator;
mod requests;

pub use messages::*;
pub use operator::*;
pub use requests::*;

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
    /// Keeps the key that shares this machine with whoever is invited, or forgets it.
    TailscaleKey = "contacts.tailscaleKey" (KeyParams) -> Tailscale, OWNER;
    /// What this owner and that of a contact wrote to each other.
    History = "contacts.history" (HistoryParams) -> Page, OWNER;
    Say = "contacts.message" (SayParams) -> Message, OWNER;
    MarkRead = "contacts.read" (ReadParams) -> Done, OWNER;
    /// Takes back a message that did not leave yet.
    CancelMessage = "contacts.cancelMessage" (CancelParams) -> Taken, OWNER;
    /// Opens a project to a contact, or changes whether its agents read what is said there.
    OpenProject = "contacts.grant" (GrantParams) -> Contact, OWNER;
    CloseProject = "contacts.revoke" (RevokeParams) -> Contact, OWNER;
    /// Answers what the agent of a contact asked.
    Decide = "contacts.decide" (DecideParams) -> Request, OWNER;
    /// Lets a letter in that waits for the owner, or sends it back.
    DecideMail = "contacts.decideMail" (DecideMailParams) -> Done, OWNER;
    /// Takes back what an agent of this machine asked.
    CancelRequest = "contacts.cancelRequest" (IdParams) -> Taken, OWNER;
    /// Two conversations write to each other no longer.
    CutRelation = "contacts.cutRelation" (IdParams) -> Done, OWNER;
    /// What two conversations in touch wrote to each other.
    TopicHistory = "contacts.topicHistory" (TopicParams) -> TopicPage, OWNER;
    /// The owner writes to an agent of a contact.
    SendHuman = "contacts.sendHuman" (SendHumanParams) -> Letter, OWNER | DEVICE;

    // What follows is for the mochi of the contacts alone, in its own conversation.

    /// All that waits for it, and who and what it may act on.
    See = "contacts.bot.view" (ThreadParams) -> Switchboard, AGENT;
    /// What the two owners said where their mochis read it.
    ReadChat = "contacts.bot.chat" (ReadChatParams) -> Page, AGENT;
    /// Answers a message that spoke to it.
    Reply = "contacts.bot.reply" (ReplyParams) -> Message, AGENT;
    /// Has a conversation work on what such a message asks.
    Work = "contacts.bot.work" (WorkParams) -> Worked, AGENT;
    /// Sends what an agent here asked to the contact it chose.
    Forward = "contacts.bot.forward" (ForwardParams) -> Request, AGENT;
    /// Puts who asked in touch with a conversation of this machine.
    Connect = "contacts.bot.connect" (ConnectParams) -> Request, AGENT;
    /// Starts one for who asked.
    StartWork = "contacts.bot.start" (StartWorkParams) -> StartedWork, AGENT;
    /// Asks the owner to open a project.
    OfferProject = "contacts.bot.share" (ShareParams) -> AskAnswer, AGENT;
    /// Shows the owner what it would do, which their yes does.
    AskOwner = "contacts.bot.askOwner" (AskOwnerParams) -> AskAnswer, AGENT;
    TurnDown = "contacts.bot.refuse" (TurnDownParams) -> Request, AGENT;
    /// Takes back what a contact reaches here. The contact stays one.
    CutOffAccess = "contacts.bot.cut" (CutOffParams) -> CutOff, AGENT;
    /// Says what becomes of something that looked dangerous.
    Judge = "contacts.bot.flag" (JudgeParams) -> Flag, AGENT;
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
    #[serde(skip_serializing_if = "none", deserialize_with = "yes_or_no")]
    pub share: Option<bool>,
    /// They come from another network, through the internet.
    #[serde(deserialize_with = "yes")]
    pub internet: bool,
    /// They are on the same local network.
    #[serde(deserialize_with = "yes")]
    pub lan: bool,
}

/// What is asked goes into the link of somebody else: a word in its place is said to be one.
fn yes_or_no<'de, D: Deserializer<'de>>(from: D) -> Result<Option<bool>, D::Error> {
    let given = Value::deserialize(from)?;
    given.as_bool().map(Some).ok_or_else(|| D::Error::custom("expected true or false"))
}

fn yes<'de, D: Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    yes_or_no(from).map(Option::unwrap_or_default)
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
    pub requests: Vec<Request>,
    pub settings: Settings,
    pub tailscale: Tailscale,
    /// The links that somebody may still come in with.
    pub invitations: usize,
    /// This core makes links for another network.
    pub internet: bool,
    /// The way in for those of another network, while there is one.
    pub funnel: Option<Funnel>,
    pub lan: Lan,
    /// The mochi that answers contacts for the owner.
    pub bot: Option<Mochi>,
    /// The conversations in touch with somebody else's, the newest first.
    pub relations: Vec<Relation>,
    /// Those that are open, then the last ones that were decided.
    pub flags: Vec<Flag>,
    /// The letters that wait for the owner, the oldest first.
    pub mail: Vec<HeldLetter>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mochi {
    pub agent_id: String,
    pub thread_id: String,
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

#[derive(Clone, Serialize, Deserialize)]
pub struct KeyParams {
    /// Null forgets it. One that is left out is a mistake.
    #[serde(deserialize_with = "Option::deserialize")]
    pub key: Option<String>,
}

/// How somebody of another network comes in, through Tailscale Funnel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Funnel {
    pub url: String,
    pub status: FunnelStatus,
    pub checked_at: Option<Time>,
    /// The internet did not learn its name for a long time, so it was turned off and on again.
    pub repaired: bool,
}

/// What the internet sees of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FunnelStatus {
    Checking,
    /// Somebody would come through.
    Ready,
    /// The name is not known yet.
    Unpublished,
    Unreachable,
    /// Nobody could be asked.
    Unknown,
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
