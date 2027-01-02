//! What a person has written and not sent yet, on whichever device they go on with it.
//!
//! A record is written whole, by a client that names the last revision it saw. One that is emptied still has a revision,
//! which tells a client that was away that its copy is old.

use crate::{
    AccountId,
    Audience::{self, About, Everyone},
    DEVICE, Done, Empty, Json, OWNER, ProjectId, ThreadId, Time, TurnId,
    call::{events, methods},
    messages::{Attachment, Kind},
    none,
    projects::ProjectParams,
    rules::given,
    threads::{CreateParams, PermissionMode},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Any};

methods! {
    List = "composer.list" (Empty) -> Json<Vec<Record>>, DEVICE;
    /// The same, a few megabytes at a time.
    ListPage = "composer.listPage" (PageParams) -> Page, DEVICE;
    Get = "composer.get" (Key) -> Record, DEVICE;
    Put = "composer.put" (PutParams) -> PutAnswer, DEVICE;
    /// A prompt from a terminal, behind those that wait.
    Enqueue = "composer.enqueue" (EnqueueParams) -> Enqueued, OWNER;
    /// A file for a record to name.
    AssetPut = "composer.asset.put" (AssetPutParams) -> Asset, DEVICE;
    AssetGet = "composer.asset.get" (Asset) -> Attachment, DEVICE;
    /// Asks the remote of a project what it has now. A new conversation in a worktree is on a screen, and starts from that.
    Expect = "drafts.expect" (ProjectParams) -> Done, DEVICE;
    /// Makes the folder or the worktree of a conversation while its first message is still being written. Nobody sees it
    /// before [`threads.create`](crate::threads::Create) names the same `preparationId`, and what a connection prepared
    /// goes with it.
    Prepare = "drafts.prepare" (CreateParams) -> Prepared, DEVICE;
    Release = "drafts.release" (ReleaseParams) -> Done, DEVICE;
}

events! {
    Updated = "composer.updated", |event| event.0.key.audience(), DEVICE;
    /// A long one changed, for a client that [asks](crate::core::Hello::accepts) for no more than that: it reads the
    /// record when a person looks at it.
    Revised = "composer.revision", |event| event.key.audience(), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    pub preparation_id: String,
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseParams {
    pub preparation_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    /// The box of a conversation, by its id.
    Inputs,
    /// A conversation that does not exist yet.
    Drafts,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub section: Section,
    pub id: String,
}

impl Key {
    /// The conversation whose box it is.
    pub fn thread(&self) -> Option<ThreadId> {
        (self.section == Section::Inputs).then(|| self.id.parse().ok()).flatten()
    }

    pub fn audience(&self) -> Audience {
        self.thread().map_or(Everyone, About)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    #[serde(flatten)]
    pub key: Key,
    /// How many times it was written; 0 for one that never was.
    pub revision: u64,
    pub updated_at: Time,
    pub value: Option<Value>,
    /// Only the connection that wrote it sees it, and it is gone with that. Never `false`.
    #[serde(default, skip_serializing_if = "none")]
    pub private_mode: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Record);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Revised {
    #[serde(flatten)]
    pub key: Key,
    pub revision: u64,
    pub updated_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Value {
    pub input: Input,
    #[serde(default, skip_serializing_if = "none")]
    pub draft: Option<Draft>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub choice: Option<Option<Choice>>,
    /// What only the clients read is kept as it came, here and below.
    #[serde(flatten)]
    pub more: Map<String, Any>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Input {
    pub text: String,
    pub attachments: Vec<Named>,
    /// The prompts that wait for the conversation to be free.
    pub queued: Vec<Queued>,
    /// They wait for the person too.
    pub paused: bool,
    #[serde(flatten)]
    pub more: Map<String, Any>,
}

/// A file, by the id its bytes have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub kind: Kind,
    pub mime_type: String,
    pub name: Option<String>,
    pub asset_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub attachments: Vec<Named>,
    /// The compaction it was written behind, and does not go without.
    #[serde(default, skip_serializing_if = "none")]
    pub after_compaction: Option<TurnId>,
    #[serde(default, skip_serializing_if = "none")]
    pub choice: Option<Choice>,
    #[serde(default, skip_serializing_if = "none")]
    pub request: Option<Request>,
    #[serde(flatten)]
    pub more: Map<String, Any>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueParams {
    pub thread_id: ThreadId,
    pub prompt: String,
    /// The same prompt sent again has the same one, and is not said twice.
    pub client_request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Enqueued {
    pub request_id: String,
    pub status: Standing,
    /// The turn it became.
    #[serde(default, skip_serializing_if = "none")]
    pub turn_id: Option<TurnId>,
    /// Why it stays in the queue.
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    Queued,
    /// The queue waits for a person.
    Held,
    Sent,
}

/// A prompt that somebody tried to send.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: String,
    pub choice: Option<Choice>,
    pub queued_at: Time,
    /// Why it stays here.
    #[serde(default, skip_serializing_if = "none")]
    pub failed: Option<String>,
    #[serde(flatten)]
    pub more: Map<String, Any>,
}

/// What a prompt was written for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub provider_id: String,
    pub account_id: AccountId,
    pub permission_mode: PermissionMode,
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub speed: Option<Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub project_id: Option<ProjectId>,
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub incognito: Option<bool>,
    #[serde(flatten)]
    pub more: Map<String, Any>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PageParams {
    /// The last one of the page before.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<Key>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub records: Json<Vec<Record>>,
    #[serde(default, skip_serializing_if = "none")]
    pub next: Option<Key>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutParams {
    #[serde(flatten)]
    pub key: Key,
    pub value: Option<Value>,
    pub expected_revision: u64,
    /// Stop what runs, and let the queue go on.
    #[serde(default)]
    pub send_now: bool,
    /// The prompt that was said about.
    #[serde(default, skip_serializing_if = "none")]
    pub send_now_for: Option<String>,
    /// The prompts that this client sent and has yet to hear of. One that was taken out since is not put back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unheard: Vec<String>,
}

/// The record as it is now, whether it was written or somebody else was faster.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PutAnswer {
    pub accepted: bool,
    pub record: Record,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetPutParams {
    pub attachment: Attachment,
    #[serde(default)]
    pub incognito: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub asset_id: String,
}
