//! A look at the journal for rows that do not fit together, for whoever repairs Boite. It says where, and never what a
//! row holds.

use crate::{OWNER, call::methods, none};
use serde::{Deserialize, Serialize};

methods! {
    /// One page of it. Nothing is repaired, and pages asked for one after the other are no proof of a whole journal.
    Inspect = "journal.inspect" (InspectParams) -> Inspection, OWNER;
}

/// The names stay those of every version: this journal keeps no row of the fourth and of the fifth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Table {
    Threads,
    Turns,
    Messages,
    TurnRequests,
    BackgroundObservations,
    CoordinationLetters,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    pub table: Table,
    pub after_rowid: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct InspectParams {
    /// Where the page before this one ended.
    #[serde(default, skip_serializing_if = "none")]
    pub cursor: Option<Cursor>,
    /// How many rows, 100 when it is not said and 500 at most.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fault {
    MissingThread,
    MissingTurn,
    TurnThreadMismatch,
    TerminalStreamingMessage,
    InvalidQueueHold,
    MalformedJson,
    InvalidForkOrigin,
    ForkOriginOwnerMismatch,
    InvalidLetterOwner,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub table: Table,
    pub row_id: u32,
    pub code: Fault,
    pub field: String,
    /// What would be right, in words that are the same for every row.
    pub expected: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inspection {
    pub issues: Vec<Finding>,
    pub checked: u32,
    pub cursor: Option<Cursor>,
    /// There are more rows.
    pub truncated: bool,
}
