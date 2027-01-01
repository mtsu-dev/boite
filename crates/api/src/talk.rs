//! What the agents of ordinary conversations find of each other, read, and write to each other.

use crate::{
    AGENT,
    Audience::{Everyone, Watchers},
    DEVICE, Done, Empty, OWNER, ThreadId, Time,
    call::{events, methods},
    contacts::{AskParams, Listed, Request},
    group::MachineParams,
    letters::{Address, End, Letter, Mode},
    none,
    shared::ThreadRef,
    threads::{ThreadParams, ThreadStatus},
};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;

/// The longest letter, in characters.
pub const LONGEST: usize = 4000;
/// The longest a command waits for a letter, in milliseconds.
pub const WAIT: u64 = 300_000;
/// What a page of a conversation holds, in entries, then in characters of each.
pub const ENTRIES: u32 = 10;
pub const ENTRY: usize = 500;
/// What a page of one entry holds, in characters.
pub const ENTRY_PAGE: usize = 16_000;
/// Why a core refuses the address of a conversation that it does not have: another machine may have it.
pub const NOT_HERE: &str = "target: no reachable thread has this address";

/// What a conversation lets others say to its agent, and its agent say to others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub mode: Mode,
    /// What it uses or changes, for the others to know.
    pub resources: String,
    /// Whether it speaks with the conversations of other projects.
    pub remote: bool,
    pub paused: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { mode: Mode::Brief, resources: String::new(), remote: true, paused: false }
    }
}

methods! {
    Get = "collaboration.get" (ThreadParams) -> Talk, DEVICE | AGENT;
    Configure = "collaboration.configure" (ConfigureParams) -> Talk, OWNER;
    /// The conversations the agent of this one may write to.
    ListContacts = "collaboration.directory" (DirectoryParams) -> Directory, DEVICE | AGENT;
    ListArchived = "collaboration.archived" (ThreadParams) -> Vec<Archived>, AGENT;
    Unarchive = "collaboration.unarchive" (UnarchiveParams) -> Named, AGENT;
    /// Those that have every word of the question, in what they are called or in what was said.
    Search = "collaboration.search" (SearchParams) -> Matches, AGENT;
    Read = "collaboration.read" (ReadParams) -> Transcript, AGENT;
    Send = "collaboration.send" (SendParams) -> Letter, AGENT;
    /// Answers with the letters that wait, or with the next one. They count as read.
    Wait = "collaboration.wait" (WaitParams) -> Arrived, AGENT;
    /// This machine, as another one is told of it.
    Identity = "collaboration.identity" (Empty) -> Peer, OWNER;
    /// The machines that are linked to this one by hand. Those of its group are not among them.
    Peers = "collaboration.peers" (Empty) -> Vec<Peer>, OWNER;
    /// Links a machine, or changes its link. Of one of the group, this only says whether its agents read the
    /// conversations of this one.
    Trust = "collaboration.trust" (TrustParams) -> Peer, OWNER;
    /// Ends a link. One of the group stays in it, and reads the conversations here no longer.
    Untrust = "collaboration.untrust" (MachineParams) -> Done, OWNER;
    /// The other people that the agent of a conversation may write to.
    People = "collaboration.contacts" (ThreadParams) -> Vec<Listed>, AGENT;
    /// Asks one of them for a conversation, a new one or a project.
    Ask = "collaboration.ask" (AskParams) -> Request, AGENT;
    /// Whether one of them answers now.
    Check = "collaboration.check" (MachineParams) -> Done, OWNER;
    /// The client that asks reaches another machine, and carries what this one says to it. Or no longer.
    Register = "collaboration.bridge.register" (RegisterParams) -> Done, OWNER;
    /// A question that a client carried here from another machine.
    Forward = "collaboration.bridge.forward" (ForwardParams) -> Carried, OWNER;
    /// What the machine answered to a question that this client [carried](Carry).
    Reply = "collaboration.bridge.reply" (ReplyParams) -> Done, OWNER;
    /// The agent of a fork tells that of the conversation it came from what it found.
    MergeBack = "threads.mergeBack" (MergeBackParams) -> Letter, DEVICE | AGENT;
}

events! {
    /// The letters of a conversation, or what it allows, are not what they were.
    Changed = "collaboration.changed", |event| Watchers(event.thread_id), DEVICE | AGENT;
    /// A question for another machine, for the client that carries them there.
    Carry = "collaboration.bridge.request", |_| Everyone, OWNER;
}

/// A machine whose agents write to those of this one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub core_id: String,
    pub name: String,
    pub url: String,
    pub public_key: String,
    /// Whether they read the conversations here.
    #[serde(default, skip_serializing_if = "none")]
    pub read_threads: Option<bool>,
    /// No address of it is known: only a client reaches it.
    #[serde(default, skip_serializing_if = "none")]
    pub via_client: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterParams {
    pub core_id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardParams {
    /// The machine that asks.
    pub core_id: String,
    pub body: String,
    pub signature: String,
}

/// What a machine answered, with its signature. Whoever carries it is not believed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Carried {
    pub status: u16,
    pub body: String,
    pub signature: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyParams {
    pub request_id: String,
    pub response: Carried,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Carry {
    pub request_id: String,
    pub from_core_id: String,
    pub to_core_id: String,
    pub body: String,
    pub signature: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrustParams {
    pub peer: Peer,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureParams {
    pub thread_id: ThreadId,
    pub config: Config,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Talk {
    #[serde(rename = "self")]
    pub own: Address,
    pub config: Config,
    /// The pause is of the core: the next words of the user end it.
    pub auto_paused: bool,
    pub messages: Vec<Seen>,
    /// Written and read in the last hour. Nothing limits them.
    pub sent: u32,
    pub send_limit: Option<u32>,
    pub wakes: u32,
    pub wake_limit: Option<u32>,
    /// What it asked of contacts, the oldest first.
    #[serde(default)]
    pub requests: Vec<Request>,
}

/// A letter, and what its other end is to the conversation that looks at it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Seen {
    #[serde(flatten, deserialize_with = "crate::apart")]
    pub letter: Letter,
    /// None where another machine said it.
    #[serde(default, skip_serializing_if = "none")]
    pub relation: Option<Relation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Relation {
    /// Its agent started this conversation.
    Starter,
    /// The agent of this one started it.
    Started,
    Parent,
    Child,
    /// A mochi that looks after this one.
    Resident,
    Project,
    OtherProject,
    /// It is at another machine of the group.
    Machine,
}

/// A conversation as the agents of others see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub core_id: String,
    pub thread_id: End,
    pub title: String,
    pub machine: String,
    pub resources: String,
    pub status: ThreadStatus,
    pub mode: Mode,
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    /// Who answers in it, and on which model. Empty, as the times are missing, for one of a contact that was only heard
    /// of.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    pub branch: Option<String>,
    /// Where it is, for one of a [shared project](crate::shared).
    #[serde(default, skip_serializing_if = "none")]
    pub shared_thread: Option<ThreadRef>,
    #[serde(default, skip_serializing_if = "none")]
    pub active_at: Option<Time>,
    pub last_completed_at: Option<Time>,
    /// A letter brings the project back.
    #[serde(default)]
    pub project_archived: bool,
    /// Why it only is to be read: it takes no letter.
    #[serde(default, skip_serializing_if = "none")]
    pub away: Option<Away>,
    #[serde(default)]
    pub paused: bool,
}

/// How a conversation was put away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Away {
    Done,
    Archived,
    Deleted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryParams {
    pub thread_id: ThreadId,
    /// The one that is looked for, as `<thread-id>` or `<machine>/<thread-id>`. The machine that it names is asked
    /// alone, which is this one for an id with nothing before it, and the others once it has no such conversation.
    #[serde(default, deserialize_with = "address", skip_serializing_if = "none")]
    pub address: Option<String>,
}

fn address<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    match Value::deserialize(from)? {
        Value::String(typed) if !typed.trim().is_empty() && typed.encode_utf16().count() <= 300 => Ok(Some(typed)),
        _ => Err(D::Error::custom("expected 1 to 300 characters")),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Directory {
    pub agents: Vec<Contact>,
    /// The machines that did not answer.
    pub unavailable: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Archived {
    pub id: ThreadId,
    pub title: String,
    pub project: Option<String>,
    pub status: ThreadStatus,
    pub branch: Option<String>,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub done: Option<bool>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnarchiveParams {
    pub thread_id: ThreadId,
    pub target: ThreadId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Named {
    pub id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    pub thread_id: ThreadId,
    pub query: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Matches {
    pub matches: Vec<Match>,
    pub unavailable: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Match {
    #[serde(flatten, deserialize_with = "crate::apart")]
    pub contact: Contact,
    /// Where the words were found: `title`, `project`, `branch`, `agent`, `resources` or `chat`.
    pub matched: Vec<String>,
    pub excerpts: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    pub thread_id: ThreadId,
    pub target: Address,
    #[serde(flatten)]
    pub page: Page,
}

/// Which part of a conversation is read.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Page {
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<Time>,
    /// One entry in full, from an `offset` on.
    #[serde(default, skip_serializing_if = "none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub offset: Option<usize>,
    /// A call of that entry, with what it gave.
    #[serde(default, skip_serializing_if = "none")]
    pub tool: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transcript {
    pub contact: Contact,
    pub entries: Vec<Entry>,
    /// Whether there is something before the first.
    pub more: bool,
}

/// A message, as another agent reads it: its words, and the names of the tools it used. What is counted of a text is
/// counted as JavaScript does.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    /// `user`, `assistant`, `system`, or `script` for what the command sent with nobody at a terminal.
    pub role: String,
    pub at: Time,
    pub text: String,
    pub tools: Vec<String>,
    /// How long the whole text is, where this is a part of it.
    #[serde(default, skip_serializing_if = "none")]
    pub length: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub offset: Option<usize>,
    /// Where the rest starts.
    #[serde(default, skip_serializing_if = "none")]
    pub next: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendParams {
    pub thread_id: ThreadId,
    pub to: Address,
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub reply_to: Option<String>,
    /// A repeated one makes no second letter.
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub from: Option<Address>,
    pub timeout_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Arrived {
    pub letters: Vec<Seen>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeBackParams {
    pub thread_id: ThreadId,
    pub summary: String,
    pub request_id: String,
}
