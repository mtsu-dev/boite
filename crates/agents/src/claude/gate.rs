//! What a turn may do before the copy of its files is made.
//!
//! The prompt does not wait for that copy: the model takes longer to answer than most need. The program asks a hook of
//! ours before each call that may change a file, and while the copy is made nobody answers it.

use super::{Claude, asks::decide};
use crate::Out;
use serde_json::json;

pub(super) const EVENT: &str = "PreToolUse";
/// All calls but those that only read, which are not worth the question.
pub(super) const CHANGES: &str = "^(?!(Read|Glob|Grep)$)";

impl Claude {
    /// A call is about to run. Whether it waits for the files.
    pub(super) fn waits_for_files(&mut self, id: &str) -> bool {
        self.gate.as_mut().map(|waiting| waiting.push(id.into())).is_some()
    }

    /// The copy is made: what waited runs, and nothing waits any more.
    pub(super) fn opens(&mut self, out: &mut Out) {
        self.gate.take().iter().flatten().for_each(|id| decide(id, &json!({}), out));
    }
}
