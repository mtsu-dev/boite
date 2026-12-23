//! What clients know of and this core does not have yet.
//!
//! A method that is not here is unknown, which a client takes as it takes an older core.
//!
//! `hooks.changed` is never told: each agent runs its hooks by itself, and says nothing of a run.

use crate::error::{Error, log};

/// What a client expects of a conversation's row and this core does not keep yet.
pub const THREAD: &str = r#"{"pendingAnswers":[]}"#;

pub fn unknown(method: &str) -> Error {
    log!("missing: {method}");
    Error::Unknown(method.into())
}
