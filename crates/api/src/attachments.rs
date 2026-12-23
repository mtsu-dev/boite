//! Files that go with a prompt: sent ahead of it, whole or in pieces, and read back from the message that holds them.

use crate::{
    AccountId, ById, DEVICE, Done, ProjectId, ThreadId,
    artifacts::CopyParams,
    call::methods,
    messages::{Attachment, PartParams},
    none,
};
use serde::{Deserialize, Serialize};

/// The most a file sent whole may weigh, all of a turn's together, and how many go with one turn.
pub const LARGEST: u64 = 5 << 20;
pub const LARGEST_TURN: u64 = 10 << 20;
pub const MOST: usize = 50;
/// The most one piece may hold.
pub const PIECE: usize = 1 << 20;
/// The images every agent reads.
pub const IMAGES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

methods! {
    /// Starts a file that comes in pieces.
    Begin = "attachments.begin" (BeginParams) -> Sent, DEVICE;
    /// The next piece. The last one gives the file, to put beside a prompt.
    Append = "attachments.append" (AppendParams) -> Appended, DEVICE;
    Cancel = "attachments.cancel" (ById) -> Done, DEVICE;
    /// A whole file, ahead of the prompt that will name it by this id.
    Upload = "attachments.upload" (UploadParams) -> Sent, DEVICE;
    /// The prompt will not name these after all.
    Release = "attachments.release" (ReleaseParams) -> Done, DEVICE;
    /// A file of a message, or a copy of a picture.
    Read = "messages.attachment" (ReadParams) -> Bytes, DEVICE;
    /// Whether the first prompt of a conversation may carry images.
    Images = "drafts.images" (ImagesParams) -> Supported, DEVICE;
    /// The sounds and videos that a model hears and sees itself.
    Media = "drafts.media" (MediaParams) -> Heard, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeginParams {
    pub name: String,
    pub mime_type: String,
    pub bytes: u64,
    /// The conversation it is for. Some take nothing but what comes inside a message.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sent {
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppendParams {
    pub id: String,
    pub offset: u64,
    /// In base64.
    pub data: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Appended {
    pub offset: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub file: Option<Attachment>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UploadParams {
    pub attachment: Attachment,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReleaseParams {
    pub ids: Vec<String>,
}

/// Which file of a message, and which copy of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    #[serde(flatten)]
    pub part: PartParams,
    #[serde(flatten)]
    pub copy: CopyParams,
    /// A client that knows no sizes asks for a screen of it, or for a thumbnail.
    #[serde(default, skip_serializing_if = "none")]
    pub display: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub thumb: Option<bool>,
}

/// The file as it is.
impl From<PartParams> for ReadParams {
    fn from(part: PartParams) -> Self {
        Self { part, copy: CopyParams::default(), display: None, thumb: None }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bytes {
    /// In base64. Empty when there is a `url`.
    pub data: String,
    /// Of a copy, which may be of another type than its picture.
    #[serde(default, skip_serializing_if = "none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImagesParams {
    pub project_id: ProjectId,
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    /// The conversation whose next prompt it is, on a model that is picked for it.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default)]
    pub worktree: bool,
    #[serde(default)]
    pub incognito: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaParams {
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
}

/// The endings of the files it takes, of each kind it takes at all.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Heard {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub video: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Supported {
    pub supported: bool,
}
