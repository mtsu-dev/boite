//! A step that runs on another machine of the group.

use crate::{ThreadId, TurnId, none, turns::Usage};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The child that does a step there. Its conversation is none of this machine, so it is never the `threadId` of the
/// execution.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Elsewhere {
    pub name: String,
    pub core_id: Option<String>,
    /// Asked twice under this name, that machine starts one child.
    pub request_id: String,
    pub child_id: Option<ThreadId>,
    /// Its last turn that was judged.
    pub turn_id: Option<TurnId>,
    /// How often it was asked for the right shape.
    pub corrections: u32,
    /// What it is asked for that, until its machine has it.
    #[serde(default, skip_serializing_if = "none")]
    pub correction: Option<Correction>,
    /// The result of a turn that left work running. The step ends on it once that is stopped there.
    #[serde(default, skip_serializing_if = "none")]
    pub accepted: Option<Taken>,
    #[serde(default, skip_serializing_if = "none")]
    pub usage_ledger: Option<Ledger>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Correction {
    pub request_id: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub turn_id: TurnId,
    pub result: Option<String>,
    pub output: Value,
}

/// What its turns used, each as it was last said, and what the attempts before it did.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    pub prior: Option<Usage>,
    pub turns: Vec<Spent>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spent {
    pub id: TurnId,
    pub usage: Usage,
}
