//! The mail of a [mochi](crate::mochis): the mailboxes it reads, through the Gmail server of MCP and nothing but read,
//! and the plan its person says yes to first.

use crate::{AGENT, AccountId, MailboxId, MochiId, OWNER, QuestionId, ThreadId, Time, TriggerId, call::methods, none};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    pub id: MailboxId,
    pub revision: u64,
    pub created_at: Time,
    pub updated_at: Time,
    pub agent_id: MochiId,
    pub provider: Provider,
    /// The MCP server it is read through. None before the first sign-in, or once that server is gone.
    pub server_id: Option<String>,
    /// The name of that server.
    pub connector: Option<String>,
    pub status: Access,
    /// The server has an OAuth client.
    pub has_client: bool,
    pub connected_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub withheld: Option<Withheld>,
    /// The mails that a sorter kept from the mochi, the newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_aside: Vec<SetAside>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Google,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Nobody signed in yet, or somebody signed out.
    Waiting,
    Connected,
    /// Google does not take its key any more.
    Lost,
}

/// Mails that Google keeps from whoever reads by a program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withheld {
    pub count: usize,
    /// How many for each reason that Google gives.
    pub reasons: BTreeMap<String, usize>,
    pub at: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAside {
    pub trigger_id: TriggerId,
    pub id: String,
    pub from: String,
    pub subject: String,
    /// ISO 8601.
    pub date: String,
    pub reason: String,
    pub at: Time,
}

/// Which mails count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Filter {
    All,
    /// All but what Gmail puts under Promotions.
    NoBulk,
}

/// The model that reads each mail first, alone, and says whether the mochi has to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sorter {
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: String,
}

/// A mail as a mochi reads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mail {
    pub id: String,
    pub from: String,
    pub to: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cc: Vec<String>,
    pub subject: String,
    /// ISO 8601.
    pub date: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub truncated: bool,
    /// Their names. Nobody reads what is in them.
    pub attachments: Vec<String>,
    pub link: String,
}

/// What the card of a plan says. The yes of a person covers this, once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub provider: Provider,
    pub client: Client,
    pub mailbox_id: MailboxId,
    pub scope: String,
    pub trigger: Planned,
    /// The name of the model that sorts.
    #[serde(default, skip_serializing_if = "none")]
    pub triage_name: Option<String>,
    /// The Gmail server that is there already.
    #[serde(default, skip_serializing_if = "none")]
    pub connector: Option<Connector>,
}

/// Where the OAuth client comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Client {
    /// The mochi makes one in the account of its person.
    Create,
    Existing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    pub name: String,
    pub prompt: String,
    pub filter: Filter,
    pub cooldown_seconds: u32,
    #[serde(default, skip_serializing_if = "none")]
    pub triage: Option<Sorter>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connector {
    pub name: String,
    pub connected: bool,
}

/// What the card says whose button opens the page of Google.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessAsk {
    pub agent_id: MochiId,
    pub mailbox_id: MailboxId,
    pub provider: Provider,
}

methods! {
    /// Asks the person, on a card, whether the mochi may read their mail. Nothing is made until they say yes.
    ProposePlan = "agents.mail.plan" (PlanParams) -> Proposed, AGENT;
    /// Gives the Gmail server its OAuth client.
    GiveClient = "agents.mail.client" (ClientParams) -> ClientGiven, AGENT;
    /// Asks the person, on a card, to sign in.
    AskAccess = "agents.mail.access" (AccessParams) -> AccessAsked, AGENT;
    /// Begins the sign-in.
    Connect = "agents.mail.connect" (ConnectParams) -> Connecting, OWNER;
    /// The models that may sort, the small ones first.
    Models = "agents.mail.models" (ModelsParams) -> ModelsKnown, AGENT;
    /// The mochi stops reading. The Gmail server stays signed in.
    Disconnect = "agents.mail.disconnect" (DisconnectParams) -> Disconnected, AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanParams {
    pub thread_id: ThreadId,
    pub name: String,
    pub prompt: String,
    pub filter: Filter,
    #[serde(default, skip_serializing_if = "none")]
    pub cooldown_seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub triage: Option<Sorter>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposed {
    pub question_id: QuestionId,
    pub mailbox: Mailbox,
    pub client: Client,
}

/// The OAuth client of a person.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pasted {
    pub client_id: String,
    pub client_secret: String,
}

/// Without the values, of which one is a secret.
impl fmt::Debug for Pasted {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an OAuth client")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    pub mailbox_id: MailboxId,
    /// The file that the browser of Boite downloaded.
    #[serde(default, skip_serializing_if = "none")]
    pub download_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub client: Option<Pasted>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientGiven {
    pub mailbox: Mailbox,
    /// The address to register on the client.
    #[serde(default, skip_serializing_if = "none")]
    pub redirect_uri: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessParams {
    pub thread_id: ThreadId,
    pub mailbox_id: MailboxId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessAsked {
    /// None when somebody is signed in already.
    #[serde(default, skip_serializing_if = "none")]
    pub question_id: Option<QuestionId>,
    pub mailbox: Mailbox,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectParams {
    #[serde(default, skip_serializing_if = "none")]
    pub mailbox_id: Option<MailboxId>,
    #[serde(default, skip_serializing_if = "none")]
    pub agent_id: Option<MochiId>,
    #[serde(default, skip_serializing_if = "none")]
    pub client: Option<Pasted>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Connecting {
    pub mailbox: Mailbox,
    /// The page to open. None when somebody is signed in already.
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub agent_id: Option<MochiId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelsKnown {
    pub models: Vec<SorterModel>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SorterModel {
    #[serde(flatten)]
    pub model: Sorter,
    pub name: String,
    pub small: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisconnectParams {
    pub mailbox_id: MailboxId,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Disconnected {
    pub mailbox: Mailbox,
}
