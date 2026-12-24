//! The files a [mochi](crate::mochis) keeps for itself: its memory, its notebooks and what is open.

use crate::{
    AGENT, DEVICE, OWNER, Time,
    call::methods,
    mochis::{Brain, MochiParams, Opened, Who},
    none,
    rules::given,
    turns::Usage,
};
use serde::{Deserialize, Serialize};

/// What it knows of one subject.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notebook {
    pub name: String,
    pub about: String,
    pub characters: usize,
    pub path: String,
    pub updated_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Text {
    #[serde(flatten)]
    pub notebook: Notebook,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hit {
    pub source: Source,
    /// The name of a notebook, or the id of a conversation.
    pub r#where: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub role: Option<Speaker>,
    pub at: Option<Time>,
    pub snippet: String,
    pub score: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Notebook,
    /// The notes it had before it had notebooks.
    Archive,
    Conversation,
    Desk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    User,
    Assistant,
}

/// Something in progress, or that waits: a line of `OPEN.md`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub state: ItemState,
    pub text: String,
    /// Days, as `2026-12-24`.
    pub opened: String,
    pub changed: String,
    #[serde(default, skip_serializing_if = "none")]
    pub due: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub blocked_by: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub see: Option<String>,
    /// Nothing moved for two weeks.
    #[serde(default, skip_serializing_if = "none")]
    pub stale: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemState {
    #[serde(rename = "doing")]
    Doing,
    #[serde(rename = "waits user")]
    WaitsUser,
    #[serde(rename = "waits other")]
    WaitsOther,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Waits {
    User,
    Other,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Items {
    pub path: String,
    pub exists: bool,
    pub items: Vec<Item>,
    pub count: usize,
    /// On its person.
    pub waiting: usize,
}

methods! {
    /// A dated line in the memory that every session begins with.
    Note = "agents.memory.note" (NoteParams) -> Brain, AGENT;
    /// Looks for words in all that it once knew.
    Recall = "agents.memory.recall" (RecallParams) -> Recalled, AGENT;
    List = "agents.notebooks.list" (Who) -> Shelf, DEVICE | AGENT;
    Read = "agents.notebook.get" (ReadParams) -> Text, DEVICE | AGENT;
    Write = "agents.notebook.note" (WriteParams) -> Written, AGENT;
    ListItems = "agents.open.list" (ListItemsParams) -> Items, DEVICE | AGENT;
    AddItem = "agents.open.add" (AddItemParams) -> Added, AGENT;
    UpdateItem = "agents.open.update" (UpdateItemParams) -> Updated, AGENT;
    CloseItem = "agents.open.close" (CloseItemParams) -> Closed, AGENT;
    /// What the last nights did to a memory.
    ListTidies = "agents.tidy.notes" (Who) -> Tidies, DEVICE | AGENT;
    /// Puts a memory in order now.
    Tidy = "agents.tidy.run" (MochiParams) -> Opened, OWNER;
    /// Gives the files of one night what they held before it.
    UndoTidy = "agents.tidy.undo" (UndoParams) -> Undone, AGENT;
}

/// Where a line goes: in place of the one that starts so, or under a heading, or at the end.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Placement {
    #[serde(default, skip_serializing_if = "none")]
    pub replace: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub section: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NoteParams {
    #[serde(flatten)]
    pub who: Who,
    pub text: String,
    #[serde(flatten)]
    pub place: Placement,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecallParams {
    #[serde(flatten)]
    pub who: Who,
    pub query: String,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recalled {
    pub query: String,
    pub hits: Vec<Hit>,
    pub more: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shelf {
    pub folder: String,
    pub notebooks: Vec<Notebook>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadParams {
    #[serde(flatten)]
    pub who: Who,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WriteParams {
    #[serde(flatten)]
    pub who: Who,
    pub name: String,
    pub text: String,
    #[serde(flatten)]
    pub place: Placement,
    /// What a new one is for.
    #[serde(default, skip_serializing_if = "none")]
    pub about: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Written {
    #[serde(flatten)]
    pub text: Text,
    pub created: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ListItemsParams {
    #[serde(flatten)]
    pub who: Who,
    /// Only those that wait for its person.
    #[serde(default, skip_serializing_if = "none")]
    pub waiting: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddItemParams {
    #[serde(flatten)]
    pub who: Who,
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub waits: Option<Waits>,
    #[serde(default, skip_serializing_if = "none")]
    pub due: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub blocked_by: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub see: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Added {
    pub item: Item,
    pub path: String,
    pub count: usize,
}

/// A field that is `null` is emptied, and one that is absent stays.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateItemParams {
    #[serde(flatten)]
    pub who: Who,
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub waits: Option<Option<Waits>>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub due: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub blocked_by: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub see: Option<Option<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated {
    pub item: Item,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloseItemParams {
    #[serde(flatten)]
    pub who: Who,
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Closed {
    pub item: Item,
    /// The file that has it now.
    pub archive: String,
    pub count: usize,
}

/// What a night did to a memory.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyNote {
    pub at: Time,
    pub status: TidyStatus,
    pub note: String,
    /// The files it wrote, by their path in the folder of the mochi.
    pub files: Vec<String>,
    /// Where they are kept as they were.
    pub backup: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub undone_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub usage: Option<Usage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TidyStatus {
    Done,
    Unchanged,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tidies {
    pub enabled: bool,
    pub running: bool,
    /// The last one first.
    pub notes: Vec<TidyNote>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoParams {
    #[serde(flatten)]
    pub who: Who,
    /// The night to undo, the last one if nobody says.
    #[serde(default, skip_serializing_if = "none")]
    pub at: Option<Time>,
    /// Even if somebody wrote in its files since.
    #[serde(default, skip_serializing_if = "none")]
    pub force: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Undone {
    pub at: Time,
    pub restored: Vec<String>,
}
