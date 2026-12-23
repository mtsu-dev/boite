//! What a page did: what an action came to, what it said, asked of its servers and downloaded.

use crate::{Time, is_false, none, rules::given};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What an action did to the page.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Acted {
    pub ok: bool,
    /// Where the page is, when the action moved it.
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub navigated: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub loading: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogs: Vec<Dialog>,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Value>,
}

/// A question of a page, and what it was told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dialog {
    /// `alert`, `confirm` or `prompt`.
    pub r#type: String,
    pub message: String,
    pub accepted: bool,
    /// What a `prompt` was given, `null` when it was dismissed.
    #[serde(default, skip_serializing_if = "none", deserialize_with = "given")]
    pub value: Option<Option<String>>,
}

/// Something a page complained of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Complaint {
    pub at: Time,
    /// `console`, `exception` or `network`.
    pub kind: String,
    pub level: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

/// One request of a page to a server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCall {
    pub id: String,
    pub at: Time,
    pub method: String,
    pub url: String,
    pub r#type: String,
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub failed: Option<String>,
}

/// The same with what it carried. What a password or a token was is never told, only how long it is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDetail {
    #[serde(flatten)]
    pub call: NetworkCall,
    pub request_headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "none")]
    pub response_headers: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub request_body: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub response_body: Option<String>,
    pub notes: Vec<String>,
    /// The line of a script that repeats it.
    pub fetch: String,
}

/// A file that a page downloaded. It waits away from every project until an agent copies it out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: String,
    pub name: String,
    /// Without its query, which can hold a token.
    pub url: String,
    pub state: DownloadState,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub total_bytes: Option<u64>,
    pub started_at: Time,
    #[serde(default, skip_serializing_if = "none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub kind: Option<DownloadKind>,
    #[serde(default, skip_serializing_if = "none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    Downloading,
    Done,
    Canceled,
    Failed,
}

/// From the most harmless to the one to beware of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadKind {
    Text,
    Image,
    Media,
    Document,
    Other,
    Archive,
    Script,
    Executable,
}
