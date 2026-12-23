//! What a merged [mochi](crate::mochis) does, by the mochi that did it before. Each is a [notebook](crate::notebooks)
//! that its person changes on a card.

use crate::{DEVICE, MochiId, OWNER, Time, call::methods, mochis::MochiParams, none};
use serde::{Deserialize, Serialize};

methods! {
    /// None for one that was never merged.
    List = "agents.domains.list" (MochiParams) -> Domains, DEVICE;
    Save = "agents.domain.save" (SaveParams) -> Domain, OWNER;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Domains {
    /// When they were merged, if that is known.
    pub at: Option<Time>,
    pub domains: Vec<Domain>,
}

/// One as the file in the folder of the mochi has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub notebook: String,
    /// The notebooks that go on where a long one stops.
    pub parts: Vec<String>,
    /// What its card says. The notebook and the routines keep the name it comes `from`.
    pub name: String,
    pub from: String,
    /// Who that was, on the machine where they were merged.
    pub agent_id: Option<String>,
    pub avatar: String,
    pub routine_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Domain {
    #[serde(flatten)]
    pub entry: Entry,
    pub role: String,
    pub instructions: String,
    /// How that mochi worked, when it is in the notebook.
    pub rules: Option<String>,
    pub characters: usize,
    /// Why the card cannot be saved.
    pub problem: Option<Problem>,
    /// Whoever saves says which one it read.
    pub revision: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Problem {
    /// A notebook is gone.
    Missing,
    /// Its headings are no longer those it was made with.
    Shape,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    pub agent_id: MochiId,
    pub notebook: String,
    pub expected_revision: String,
    pub name: String,
    pub role: String,
    pub instructions: String,
    #[serde(default, skip_serializing_if = "none")]
    pub rules: Option<String>,
}
