//! What an agent publishes in its conversation: a file as it is now, the proof of what it says.

use crate::{AGENT, DEVICE, MessageId, ThreadId, call::methods, messages::Message, none};
use serde::{Deserialize, Serialize};

/// The most a published file may weigh.
pub const HEAVIEST: u64 = 512 << 20;

methods! {
    /// Keeps a file of the folder of the conversation as it is now, and shows it there.
    Publish = "artifacts.publish" (PublishParams) -> Message, AGENT;
    /// Quotes a line that a command of the conversation printed, with a capture beside it if there is one.
    Prove = "artifacts.prove" (ProveParams) -> Message, AGENT;
    /// Where to fetch a published file that does not travel with its message.
    Read = "artifacts.read" (ReadParams) -> Fetched, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishParams {
    pub thread_id: ThreadId,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProveParams {
    pub thread_id: ThreadId,
    /// The message whose command printed the line. The last one that did, when nobody says.
    #[serde(default, skip_serializing_if = "none")]
    pub message_id: Option<MessageId>,
    pub line: String,
    /// What the line does not prove.
    pub unchecked: String,
    #[serde(default, skip_serializing_if = "none")]
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub artifact_id: String,
    #[serde(flatten)]
    pub copy: CopyParams,
}

/// Which copy of a picture a client wants, and how.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyParams {
    /// The longest side it is shown at, in pixels: one of [`SIZES`].
    #[serde(default, skip_serializing_if = "none")]
    pub preview_max: Option<u32>,
    /// Whether the client can fetch an address of this core.
    #[serde(default, skip_serializing_if = "none")]
    pub ticket: Option<bool>,
}

/// The sizes a picture has copies in.
pub const SIZES: [u32; 12] = [192, 320, 384, 480, 576, 704, 832, 1024, 1280, 1536, 1792, 2048];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    /// A path of the core, good for a few minutes, or the very bytes as `data:`.
    pub url: String,
    pub bytes: u64,
    pub mime_type: String,
    pub name: String,
}
