//! What a codec wants to know that the agent only writes in its own files.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Look {
    /// The last step of a conversation of Antigravity, or the last one since another.
    LastStep { conversation: String, after: Option<i64> },
    /// The agents that these calls of Antigravity started.
    Children { conversation: String, calls: Vec<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    LastStep(Step),
    Children {
        launched: usize,
        /// What is still at work, by the names it has there.
        at_work: BTreeSet<String>,
        /// One came back, and the agent has not said anything of it yet.
        owes_answer: bool,
    },
    /// The files cannot be read, or are not there.
    Nothing,
}

/// A step of a conversation, if it has any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub at: Option<i64>,
    /// What went wrong in it.
    pub error: Option<String>,
    /// It is an answer.
    pub answered: bool,
}
