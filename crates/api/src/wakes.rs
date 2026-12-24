//! What wakes an agent from outside: a job of BoiteOS that it started has ended.

use crate::{OWNER, TurnId, call::methods};
use serde::{Deserialize, Serialize};

methods! {
    /// Once for each job, however often it is told. Another program reads the outcome.
    JobWake = "threads.jobWake" (JobWakeParams) -> Outcome, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobWakeParams {
    /// Of a conversation that may be gone, so any text is one.
    pub thread_id: String,
    pub job: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Outcome {
    Started {
        turn_id: TurnId,
    },
    /// Its agent has something else to do first.
    Queued,
    Duplicate,
    Ignored {
        reason: String,
    },
}
