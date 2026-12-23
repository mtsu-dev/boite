//! What the team of Boite has to say to everybody.

use crate::{
    Audience, DEVICE, Empty, Time,
    call::{events, methods},
    none,
    policy::Block,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

methods! {
    /// Those for this build, the newest first. They are looked for now and then while somebody asks.
    List = "announcements.list" (Empty) -> State, DEVICE;
    MarkRead = "announcements.markRead" (MarkReadParams) -> State, DEVICE;
    /// The note of an installed version in the language of the person. A title model writes it, once for everybody.
    Translate = "announcements.translate" (TranslateParams) -> Vec<Section>, DEVICE;
}

events! {
    State = "announcements.changed", |_| Audience::Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// What was new in this version and in those before it here, the newest first.
    #[serde(default, skip_serializing_if = "none")]
    pub versions: Option<Vec<ListedNote>>,
    pub items: Vec<Listed>,
    /// When they were last heard of.
    pub fetched_at: Option<Time>,
    /// Why the last look failed. What was known stays.
    pub error: Option<String>,
    /// The administrator of this machine does not let it look.
    pub blocked: Option<Blocked>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Blocked {
    #[serde(flatten)]
    pub block: Block,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listed {
    #[serde(flatten)]
    pub item: Announcement,
    pub read: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    pub id: String,
    /// A date in the words of ISO 8601, and so is `expires`.
    pub at: String,
    /// The builds it is for, when that is not all of them.
    #[serde(default, skip_serializing_if = "none")]
    pub channels: Option<Vec<Channel>>,
    #[serde(default, skip_serializing_if = "none")]
    pub min_version: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_version: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub expires: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    /// By language. English is always there.
    pub text: BTreeMap<String, Words>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Nightly,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Words {
    pub title: String,
    pub body: String,
}

/// Plain text that comes with the version it speaks of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionNote {
    pub version: String,
    pub at: String,
    pub text: NoteText,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteText {
    pub en: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub heading: String,
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ListedNote {
    #[serde(flatten)]
    pub note: VersionNote,
    /// Whether it is the one of the version that runs. Only that one can be unread.
    pub current: bool,
    pub read: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TranslateParams {
    pub version: String,
    /// `fr`, the one language an interface has besides English.
    pub locale: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MarkReadParams {
    /// Those of announcements, and `version:<version>` for the note of this version.
    pub ids: Vec<String>,
    /// Makes the note of this version unread again.
    #[serde(default, skip_serializing_if = "none")]
    pub undo: Option<bool>,
}
