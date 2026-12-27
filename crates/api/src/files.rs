//! The files of the folder a conversation works in.

use crate::{
    AGENT, DEVICE, OWNER, ThreadId, Time,
    call::methods,
    git::{GitChange, GitDiff},
    is_false, none,
    threads::ThreadParams,
    wire::Problem,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    /// From the folder of the conversation, with `/`.
    pub path: String,
    pub kind: FileKind,
    pub bytes: Option<u64>,
    pub modified_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    File,
    Dir,
}

/// Text comes with the answer. Anything else is fetched at `url`, a path of the core good for a few minutes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileContent {
    pub path: String,
    pub bytes: u64,
    pub modified_at: Time,
    #[serde(flatten)]
    pub content: Content,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Content {
    Text {
        text: String,
        truncated: bool,
        language: Option<String>,
        /// Not all of it is UTF-8: each byte that is not became a sign that stands for it, and to save this loses them.
        #[serde(default, skip_serializing_if = "is_false")]
        lossy: bool,
        /// Where the file is fetched as it is, when this text is not: it is lossy, or cut.
        #[serde(default, skip_serializing_if = "none")]
        url: Option<String>,
    },
    Image(Fetched),
    Video(Fetched),
    Audio(Fetched),
    Binary(Fetched),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fetched {
    pub mime: String,
    pub url: String,
    /// A PDF small enough to preview, in base64.
    #[serde(default, skip_serializing_if = "none")]
    pub data: Option<String>,
}

methods! {
    List = "files.list" (ListParams) -> Vec<FileEntry>, DEVICE | AGENT;
    Read = "files.read" (FileParams) -> FileContent, DEVICE | AGENT;
    /// The files a link in a message may mean.
    Locate = "files.locate" (FileParams) -> Vec<String>, OWNER;
    Write = "files.write" (WriteParams) -> Written, OWNER;
    /// Outside a repository, what the calls of the agent changed.
    ListChanged = "files.changes" (ThreadParams) -> Changed, DEVICE | AGENT;
    ChangeDiff = "files.changeDiff" (FileParams) -> AgentDiff, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub thread_id: ThreadId,
    #[serde(default)]
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileParams {
    pub thread_id: ThreadId,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteParams {
    pub thread_id: ThreadId,
    pub path: String,
    pub text: String,
    /// A file that is there stays as it is, and the call says that its name is taken.
    #[serde(default, skip_serializing_if = "is_false")]
    pub only_new: bool,
}

/// What says so in the data of the refusal.
pub const TAKEN: &str = "taken";

/// Whether a file was not written for its name is taken.
pub fn is_taken(problem: &Problem) -> bool {
    problem.data.as_ref().is_some_and(|data| data[TAKEN] == true)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub bytes: u64,
    pub modified_at: Time,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Changed {
    pub changes: Vec<GitChange>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentDiff {
    #[serde(flatten)]
    pub diff: GitDiff,
    /// The sides are only what the calls wrote, for the file changed since.
    pub partial: bool,
}
