//! What clients know of and this core does not have yet.
//!
//! A method that is not here is unknown, which a client takes as it takes an older core. These stay unknown on purpose:
//! - `drafts.prepare` and `drafts.release`: a conversation and its worktree of 2,000 files take 100 ms, so nothing is
//!   made before it is asked for. No client asks without the feature `draftPreparation`.
//! - `composer.revision`: a size told ahead of a large box. `composer.updated` always carries the whole box.
//!
//! `hooks.changed` is never told: each agent runs its hooks by itself, and says nothing of a run.

use crate::error::{Error, log};

/// What a client expects of a conversation's row and this core does not keep yet.
pub const THREAD: &str = r#"{"pendingAnswers":[]}"#;

pub fn unknown(method: &str) -> Error {
    log!("missing: {method}");
    Error::Unknown(method.into())
}
