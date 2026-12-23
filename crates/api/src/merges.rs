//! Several [mochis](crate::mochis) of a machine made into one, and that undone.

use crate::{MochiId, OWNER, ThreadId, Time, call::methods, none};
use serde::{Deserialize, Serialize};

methods! {
    /// All those that are there, and what the chosen ones would make. Nothing is written.
    Preview = "agents.merge.preview" (PreviewParams) -> Previewed, OWNER;
    /// A new one that knows and does what they did. They are put away as they were.
    Merge = "agents.merge" (MergeParams) -> Merged, OWNER;
    Undo = "agents.merge.undo" (UndoParams) -> Undone, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewParams {
    #[serde(default)]
    pub agent_ids: Vec<MochiId>,
    #[serde(default, skip_serializing_if = "none")]
    pub into: Option<MochiId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Previewed {
    pub candidates: Vec<Candidate>,
    /// None for fewer than two that can be merged.
    pub plan: Option<Plan>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub agent_id: MochiId,
    pub name: String,
    pub domain: String,
    pub avatar: String,
    pub status: crate::mochis::Standing,
    /// The characters of its memory and its notebooks.
    pub memory: usize,
    pub blocked: Option<Block>,
}

/// Why one cannot be merged now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Block {
    /// It comes with Boite.
    Builtin,
    Busy,
    /// Its person has something to answer, which would be lost.
    Waiting,
    Moving,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// The one it is merged into comes first.
    pub agent_ids: Vec<MochiId>,
    /// The one whose face and model it takes.
    pub into: MochiId,
    pub notebooks: Vec<Notebook>,
    /// Always 0: a mochi has no projects of its own any more.
    pub projects: usize,
    pub routines: usize,
    pub triggers: usize,
    pub threads: usize,
    pub connectors: Vec<String>,
    /// All of theirs together, or none when one has no limit.
    pub budget_usd: Option<f64>,
    pub rules: Rules,
    /// Where they worked, which stays as it is.
    #[serde(default, skip_serializing_if = "none")]
    pub work_folders: Option<WorkFolders>,
    /// The routines that run a command, which it runs in another folder.
    #[serde(default, skip_serializing_if = "none")]
    pub checks: Option<usize>,
    /// Why it cannot be done, if it cannot.
    pub problems: Vec<Excess>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notebook {
    pub name: String,
    /// The mochi it comes from.
    pub from: String,
    pub characters: usize,
}

/// How each of them works, in one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    pub characters: usize,
    pub max: usize,
    /// The parts that several have the same.
    pub shared: usize,
    /// They are too long together: each goes to a notebook.
    pub split: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkFolders {
    pub files: u64,
    pub bytes: u64,
    pub more: bool,
    pub mochis: usize,
}

/// What would be more than one mochi holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Excess {
    Rights { list: String, lines: usize, max: usize },
    Notebooks { count: usize, max: usize },
    Skills { count: usize, max: usize },
    Routines { count: usize, max: usize },
    Triggers { count: usize, max: usize },
    Mailboxes { count: usize, max: usize },
    Remote { count: usize, max: usize },
    Rules { characters: usize, max: usize },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeParams {
    pub agent_ids: Vec<MochiId>,
    pub into: MochiId,
    pub name: String,
    /// The same request makes one mochi, however often it comes.
    #[serde(default, skip_serializing_if = "none")]
    pub request_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Merged {
    pub agent_id: MochiId,
    pub thread_id: ThreadId,
    pub name: String,
    pub from: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoParams {
    pub agent_id: MochiId,
    #[serde(default, skip_serializing_if = "none")]
    pub request_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Undone {
    pub agent_ids: Vec<MochiId>,
}

/// What one was made of, for as long as nobody undid it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Origins {
    pub at: Time,
    pub from: Vec<Old>,
    /// Why it cannot be undone now.
    pub undo: Option<UndoBlock>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Old {
    pub agent_id: MochiId,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UndoBlock {
    Gone,
    /// Its person brought one of them back.
    Restored,
    MergedAgain,
    Busy,
}
