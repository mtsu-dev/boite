//! What an agent publishes in its conversation: a file as it is now, the proof of what it says, a page it wrote.

use crate::{AGENT, DEVICE, Done, MessageId, ThreadId, call::methods, messages::Message, none};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most a published file may weigh.
pub const HEAVIEST: u64 = 512 << 20;

methods! {
    /// Keeps a file of the folder of the conversation as it is now, and shows it there.
    Publish = "artifacts.publish" (PublishParams) -> Message, AGENT;
    /// Quotes a line that a command of the conversation printed, with a capture beside it if there is one.
    Prove = "artifacts.prove" (ProveParams) -> Message, AGENT;
    /// Draws a page of the folder in the conversation.
    View = "artifacts.view" (ViewParams) -> Viewed, AGENT;
    /// Tries such a page, and shows it to nobody but the agent.
    Check = "artifacts.viewCheck" (CheckParams) -> Checked, AGENT;
    /// Where to frame a page that an answer has in its own text.
    Block = "artifacts.viewBlock" (BlockParams) -> Address, DEVICE;
    /// Serves a page of the folder as it is on the disk, with the files beside it, and opens it in the panel.
    Preview = "artifacts.preview" (PageParams) -> Previewing, AGENT;
    ClosePreview = "artifacts.previewClose" (PageParams) -> Done, AGENT;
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
    /// Whether the address is one to frame, for a page.
    #[serde(default)]
    pub view: bool,
    /// The address it has already, for one that shows it longer than an address is good for.
    #[serde(default, skip_serializing_if = "none")]
    pub renew: Option<String>,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewParams {
    pub thread_id: ThreadId,
    pub path: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Viewed {
    pub message: Message,
    /// Whether a browser of this machine opened the page, and found nothing wrong.
    pub checked: bool,
    pub advice: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckParams {
    pub thread_id: ThreadId,
    pub path: String,
    /// Runs in the page once it is there.
    #[serde(default, skip_serializing_if = "none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub scheme: Option<Scheme>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checked {
    pub checked: bool,
    pub errors: Vec<String>,
    pub advice: Vec<String>,
    pub captures: Vec<Capture>,
}

/// The page as it is at one width.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Capture {
    /// Of the page, without the few pixels around it.
    pub width: u32,
    pub height: u32,
    /// In base64.
    pub png: String,
    /// What the script gave.
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlockParams {
    pub html: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Address {
    pub url: String,
}

/// A page, by its path in the folder of the conversation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageParams {
    pub thread_id: ThreadId,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Previewing {
    pub url: String,
    /// Whether anybody had the conversation open.
    pub shown: bool,
}
