//! Secrets: a key a person lends to an agent, which uses it by its reference and never reads it.
//!
//! A [`Typed`] value goes one way, from a person to the core. Everything else here is about it, and never holds it.

use crate::{
    AGENT,
    Audience::About,
    DEVICE, Done, ProjectId, ThreadId, Time, TurnId,
    call::{events, methods},
    incidents::Scope,
    is_false, none,
    text::texts,
    threads::AboutParams,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
use std::{collections::BTreeMap, fmt, path::PathBuf, str::FromStr};
use zeroize::Zeroizing;

/// What a person typed on a card or pasted. It is read from the wire and opened once: nothing prints it, copies it,
/// compares it or writes it, and the memory it was in is wiped.
pub struct Typed(Zeroizing<String>);

impl Typed {
    pub fn open(self) -> Zeroizing<String> {
        self.0
    }
}

impl<'de> Deserialize<'de> for Typed {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        // The error of a library shows what it found instead.
        let typed = String::deserialize(from).map_err(|_| de::Error::custom("expected text"))?;
        Ok(Self(Zeroizing::new(typed)))
    }
}

impl Serialize for Typed {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(ser::Error::custom("a value is written nowhere"))
    }
}

/// What an agent calls a value by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SecretRef(String);

impl SecretRef {
    /// `prefix` goes between the start of every reference and its random letters.
    pub fn new(prefix: &str) -> Self {
        let letters: [u8; 20] = crate::random("");
        Self(format!("secret:sec_{prefix}{}", str::from_utf8(&letters).expect("they are letters")))
    }
}

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SecretRef {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let is_one = text.strip_prefix("secret:sec_").is_some_and(|id| {
            (8..=64).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
        });
        // What it is instead stays unsaid: it may well be the value, given by mistake.
        if is_one { Ok(Self(text.into())) } else { Err("expected a temporary secret:<id>; ask for it again") }
    }
}

/// What a card goes by. Whoever asks may choose it, to find the same card again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CardId(String);

impl CardId {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let letters: [u8; 25] = crate::random("sreq_");
        Self(str::from_utf8(&letters).expect("they are letters").into())
    }
}

impl fmt::Display for CardId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for CardId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
        let is_one = (8..=64).contains(&text.len()) && text.bytes().all(is_letter);
        if is_one { Ok(Self(text.into())) } else { Err("expected 8 to 64 letters, digits, _ or -") }
    }
}

texts!(SecretRef, CardId);

/// How long an agent may use a value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifetime {
    /// One use, soon, in the turn that asked.
    #[default]
    Once,
    Turn,
    Hour,
    Conversation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    Pending,
    Saved,
    Declined,
    Cancelled,
    TimedOut,
}

/// A card that asks a person for a value.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretRequest {
    pub id: CardId,
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub name: String,
    pub reason: String,
    pub placeholder: Option<String>,
    pub status: CardStatus,
    pub r#ref: Option<SecretRef>,
    pub expires_at: Time,
    pub created_at: Time,
}

/// A value the core holds for a conversation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretHeld {
    pub r#ref: SecretRef,
    pub request_id: CardId,
    pub thread_id: ThreadId,
    pub name: String,
    pub lifetime: Lifetime,
    pub created_at: Time,
    pub expires_at: Option<Time>,
    pub uses: u32,
    pub last_used_at: Option<Time>,
}

methods! {
    /// An agent asks for a value. The answer comes once the card is closed.
    Ask = "secrets.ask" (AskParams) -> AskAnswer, AGENT;
    Answer = "secrets.answer" (AnswerParams) -> Done, DEVICE;
    Pending = "secrets.pending" (AboutParams) -> Vec<SecretRequest>, DEVICE;
    Use = "secrets.use" (UseParams) -> Used, AGENT;
    /// Keeps what a person pasted where they write. Their prompt has the references, and lends the values by them.
    Protect = "secrets.protect" (ProtectParams) -> Protected, DEVICE;
    Held = "secrets.held" (AboutParams) -> HeldAnswer, DEVICE | AGENT;
    Revoke = "secrets.revoke" (RevokeParams) -> Revoked, DEVICE | AGENT;
    /// Nothing is kept for a project any more. It still tells a client whether it may send a value.
    List = "secrets.list" (Scope) -> Listed, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskParams {
    pub thread_id: ThreadId,
    pub name: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "none")]
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub timeout_minutes: Option<u32>,
    /// The same one again is the same card.
    #[serde(default, skip_serializing_if = "none")]
    pub request_id: Option<CardId>,
    /// Of a key that a project had. None has any more.
    #[serde(default, skip_serializing_if = "is_false")]
    pub replace: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskAnswer {
    pub request_id: CardId,
    pub outcome: CardStatus,
    pub r#ref: Option<SecretRef>,
    pub storage: Storage,
    #[serde(default, skip_serializing_if = "none")]
    pub lifetime: Option<Lifetime>,
    /// `null` for one that no hour ends.
    #[serde(default, deserialize_with = "crate::rules::given", skip_serializing_if = "none")]
    pub expires_at: Option<Option<Time>>,
}

/// Where values are held.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    Memory,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    pub thread_id: ThreadId,
    pub request_id: CardId,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Typed>,
    #[serde(default)]
    pub lifetime: Lifetime,
    #[serde(default)]
    pub declined: bool,
    /// For the project, as older clients could ask. Nothing is.
    #[serde(default)]
    pub keep: bool,
}

/// For a conversation, or for one that is yet to be made in this project.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtectParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub project_id: Option<ProjectId>,
    pub values: Vec<Typed>,
    pub lifetime: Lifetime,
}

/// One for each value, in their order.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Protected {
    pub refs: Vec<SecretRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UseParams {
    pub thread_id: ThreadId,
    pub r#ref: SecretRef,
    pub r#use: Door,
}

/// The two ways a value leaves the core: into a file, or to a process.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Door {
    Write(WriteUse),
    /// The value is in a variable of the command.
    Run(CommandUse),
    /// The command reads it.
    Pipe(CommandUse),
}

/// `key=<value>` in a file that git ignores.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteUse {
    pub path: String,
    pub key: String,
    #[serde(default)]
    pub allow_unignored: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandUse {
    /// The variable.
    #[serde(default, skip_serializing_if = "none")]
    pub r#as: Option<String>,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Of whoever asks, or the command has that of the core.
    #[serde(default, skip_serializing_if = "none")]
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub timeout_ms: Option<u64>,
    /// The same program with these arguments, and nothing to read, has to go well first.
    #[serde(default, skip_serializing_if = "none")]
    pub check_args: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Used {
    Write { path: String, replaced: bool },
    Run(Ran),
    Pipe(Ran),
}

/// How a command went, with the value masked in what it said.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// It said more than is kept.
    pub truncated: bool,
    pub timed_out: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeldAnswer {
    pub held: Vec<SecretHeld>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeParams {
    pub thread_id: ThreadId,
    pub r#ref: SecretRef,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Revoked {
    /// `false` when it was gone already.
    pub revoked: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub secrets: [(); 0],
    pub storage: Storage,
    /// Whether nobody else can read what this client sends.
    pub encrypted: bool,
    /// It knows [`Protect`].
    pub protect_paste: bool,
}

events! {
    Requested = "secret.requested", |event| About(event.0.thread_id), DEVICE;
    Resolved = "secret.resolved", |event| About(event.thread_id), DEVICE;
    HeldChanged = "secret.held", |event| About(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Requested(pub SecretRequest);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub request_id: CardId,
    pub thread_id: ThreadId,
    pub status: CardStatus,
    pub r#ref: Option<SecretRef>,
    #[serde(default, skip_serializing_if = "none")]
    pub lifetime: Option<Lifetime>,
}

/// All that a conversation holds, whenever some of it changes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldChanged {
    pub thread_id: ThreadId,
    pub held: Vec<SecretHeld>,
}
