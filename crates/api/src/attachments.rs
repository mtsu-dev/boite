//! Files that go with a prompt: sent ahead of it, whole or in pieces, and read back from the message that holds them.

use crate::{
    AccountId, DEVICE, Done, ProjectId,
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
    Cancel = "attachments.cancel" (CancelParams) -> Done, DEVICE;
    /// A whole file, ahead of the prompt that will name it by this id.
    Upload = "attachments.upload" (UploadParams) -> Sent, DEVICE;
    /// The prompt will not name these after all.
    Release = "attachments.release" (ReleaseParams) -> Done, DEVICE;
    /// The bytes of a file of a message.
    Read = "messages.attachment" (PartParams) -> Bytes, DEVICE;
    /// Whether the first prompt of a conversation may carry images.
    Images = "drafts.images" (ImagesParams) -> Supported, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeginParams {
    pub name: String,
    pub mime_type: String,
    pub bytes: u64,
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
pub struct CancelParams {
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UploadParams {
    pub attachment: Attachment,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReleaseParams {
    pub ids: Vec<String>,
}

/// In base64.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bytes {
    pub data: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImagesParams {
    pub project_id: ProjectId,
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Supported {
    pub supported: bool,
}
