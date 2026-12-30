//! The files of a message: those of a prompt, of an answer, and what a page shows before it has their bytes.

use crate::none;
use serde::{Deserialize, Serialize};

/// An image of a prompt or of an answer. Its bytes are in base64 when they are there.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub mime_type: String,
    pub data: String,
    pub alt: Option<String>,
    #[serde(flatten)]
    pub outline: Outline,
}

/// Any other file. The bytes of a very large one never travel: `data` is what an [`Attachment`] names it by.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub mime_type: String,
    pub data: String,
    pub name: Option<String>,
    /// The path it was published from, in the folder of the conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
    #[serde(flatten)]
    pub outline: Outline,
}

/// A file an agent published that never travels with its message: `artifacts.read` says where to fetch it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    /// Its id among the files of the core.
    pub id: String,
    pub mime_type: String,
    pub name: String,
    /// The path it was published from, in the folder of the conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
    /// How an answer names it, for one that was published because it did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answer_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub window_capture: Option<bool>,
    /// Set for a page that is drawn in the conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub view: Option<InlineView>,
    #[serde(flatten)]
    pub outline: Outline,
}

/// How a page stands in the conversation before it says its own height.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineView {
    pub title: String,
    pub height: u32,
    /// On a phone.
    #[serde(default, skip_serializing_if = "none")]
    pub narrow_height: Option<u32>,
    /// The path of the page. A later one of the same turn takes its place.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
}

/// What a page shows of a file before it has its bytes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outline {
    #[serde(default, skip_serializing_if = "none")]
    pub data_deferred: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub preview: Option<String>,
    /// Boite no longer has the file.
    #[serde(default, skip_serializing_if = "none")]
    pub gone: Option<bool>,
}

/// What a client sends beside a prompt.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub kind: Kind,
    pub mime_type: String,
    /// Its bytes in base64, or `upload:<id>:<bytes>` for a file the core has already.
    pub data: String,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Image,
    File,
}
