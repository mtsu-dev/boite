//! What the machine keeps of the conversations that are old: the files of their agents, packed.

use crate::{
    AGENT, Audience, Empty, OWNER, ThreadId, Time,
    call::{events, methods},
    none,
    settings::TranscriptPolicy,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

methods! {
    /// What a mode would do now. Nothing changes.
    Preview = "transcripts.preview" (PreviewParams) -> Forecast, OWNER;
    Read = "transcripts.progress" (Empty) -> Progress, OWNER;
    /// Packs the files that no conversation names, once nobody has written to them for `days`.
    CompactUnlinked = "transcripts.compactUnlinked" (UnlinkedParams) -> Progress, OWNER;
    /// What is packed, the last that moved first.
    List = "transcripts.list" (ListParams) -> Vec<Packed>, AGENT;
    /// What went wrong in it, the last first.
    Failures = "transcripts.failures" (FailuresParams) -> Vec<Failure>, AGENT;
    /// The records of one file, in the order in which its agent wrote them.
    Open = "transcripts.read" (OpenParams) -> Page, AGENT;
}

events! {
    Progress = "transcripts.progress", |_| Audience::Everyone, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreviewParams {
    pub policy: TranscriptPolicy,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct UnlinkedParams {
    /// 0 or more.
    #[serde(default)]
    pub days: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forecast {
    pub policy: TranscriptPolicy,
    /// The files of the agents, and what is packed.
    pub total_bytes: u64,
    pub archive_bytes: u64,
    pub compact: Step,
    pub erase: Step,
    pub images: Images,
    /// A guess, for what is packed.
    pub freed_bytes: u64,
    /// How much of a file its pack weighs, in a sample of those of this machine.
    pub kept_ratio: Option<f64>,
    /// What no conversation names.
    pub unlinked: Unlinked,
    /// What of it would be packed now if that were done by itself, the folders of the person's own logins included. An older core
    /// does not say.
    #[serde(default)]
    pub automatic: Automatic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub threads: u32,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Images {
    pub count: u32,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Unlinked {
    pub sessions: u32,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Automatic {
    pub sessions: u32,
    /// A guess, as every weight of a pack.
    pub freed_bytes: u64,
}

/// The work under way, or the last there was since the core started.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub running: bool,
    pub compacted: u32,
    pub erased: u32,
    pub freed_bytes: u64,
    pub remaining: u32,
    pub last_error: Option<String>,
    pub finished_at: Option<Time>,
}

/// In all three an agent names the conversation it speaks for as `threadId`, and the one it asks about otherwise.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListParams {
    #[serde(skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    /// What its title or its folder has in it, or its id.
    #[serde(skip_serializing_if = "none")]
    pub query: Option<String>,
    /// 50 when absent, and 500 at most.
    #[serde(skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

/// A conversation, or a file that no conversation named.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Packed {
    /// What it is called here. It is no longer the id of a conversation once that one is erased.
    pub thread_id: String,
    pub title: String,
    pub project_path: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub created_at: Option<Time>,
    pub updated_at: Option<Time>,
    /// `null` while the conversation is still in the app.
    pub deleted_at: Option<Time>,
    pub compacted_at: Time,
    /// The files of records, what they hold, and what all of it weighs.
    pub sessions: usize,
    pub records: u64,
    pub bytes: u64,
    pub failures: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FailuresParams {
    #[serde(skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    /// All of them when absent.
    #[serde(skip_serializing_if = "none")]
    pub conversation: Option<String>,
    /// What its words, its tool or its kind has in it.
    #[serde(skip_serializing_if = "none")]
    pub query: Option<String>,
    /// 100 when absent, and 1000 at most.
    #[serde(skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub thread_id: String,
    pub session_id: String,
    /// Which record says it.
    pub line: u64,
    pub at: Option<Time>,
    /// `tool`, `turn`, `api` or `system`, or what the agent called it.
    pub kind: String,
    pub tool: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    pub conversation: String,
    /// The first when absent.
    #[serde(default, skip_serializing_if = "none")]
    pub session_id: Option<String>,
    /// The line it goes on from.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<u64>,
    /// All when absent or empty.
    #[serde(default, skip_serializing_if = "none")]
    pub kinds: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub query: Option<String>,
    /// 100 when absent, and 500 at most.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub session_id: Option<String>,
    pub sessions: Vec<String>,
    pub records: Vec<Record>,
    /// The line to go on from, `null` at the end of the file.
    pub next: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub line: u64,
    pub record: Value,
}
