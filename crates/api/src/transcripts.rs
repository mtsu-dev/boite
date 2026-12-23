//! What the machine keeps of the conversations that are old: the files of their agents, packed.

use crate::{
    Audience, Empty, OWNER, Time,
    call::{events, methods},
    settings::TranscriptPolicy,
};
use serde::{Deserialize, Serialize};

methods! {
    /// What a mode would do now. Nothing changes.
    Preview = "transcripts.preview" (PreviewParams) -> Forecast, OWNER;
    Read = "transcripts.progress" (Empty) -> Progress, OWNER;
    /// Packs the files that no conversation names, once nobody has written to them for `days`.
    CompactUnlinked = "transcripts.compactUnlinked" (UnlinkedParams) -> Progress, OWNER;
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
    pub days: u32,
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
