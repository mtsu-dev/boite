//! Between two requests of a turn, where its conversation can go on in a compacted copy.
//!
//! The program runs a hook of ours once all the calls of an answer ended, and another as it is about to sum up its
//! conversation. It waits for both, and meanwhile the core [says](crate::Codec::goes_on) where the turn goes on.

use super::{Claude, asks::decide, limit::Limit, request};
use crate::{
    Event, Out, Stand,
    read::{list, string, words},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// What the program is told as its turn ends for a copy.
const TAKEN: &str = "Boite goes on with the session compacted in the background";
/// How long the results of the calls that just ended may come after the hook.
pub(super) const COMES: Duration = Duration::from_secs(1);

/// A hook of ours that waits for the core.
#[derive(Debug, Serialize, Deserialize)]
pub struct Held {
    request: String,
    /// The calls it comes after.
    calls: Vec<String>,
    /// It is about to sum up its conversation.
    sums_up: bool,
    /// It only waits for what is added to its turn, and there is no copy to go on in.
    #[serde(default)]
    is_open: bool,
}

impl Held {
    pub fn is(&self, request: &str) -> bool {
        self.request == request
    }

    pub fn is_between(&self) -> bool {
        !self.sums_up
    }

    pub fn is_for_copy(&self) -> bool {
        !self.is_open
    }
}

impl Claude {
    /// It is between two requests. Whether it waits there for the core.
    pub(super) fn stops_by(&mut self, id: &str, input: &Value) -> bool {
        let calls = list(&input["tool_calls"]).filter_map(|call| string(&call["tool_use_id"])).collect();
        if self.holds(input, Held { request: id.into(), calls, sums_up: false, is_open: false }) {
            return true;
        }
        // What is added reaches it here. A few milliseconds later, it would take that after the next calls only.
        let is_own = !input["agent_id"].is_string();
        let turn = self.turn.as_mut().filter(|turn| is_own && !turn.interrupted && !turn.swaps);
        let held = Held { request: id.into(), calls: vec![], sums_up: false, is_open: true };
        turn.map(|turn| {
            turn.foreground = None;
            turn.held = Some(held);
        })
        .is_some()
    }

    /// It is about to sum up its conversation. Whether it waits for the core, that may have a copy.
    pub(super) fn is_full(&mut self, id: &str, input: &Value, out: &mut Out) -> bool {
        if self.turn.is_none() || input["agent_id"].is_string() {
            return false;
        }
        let (how, tokens) = (words(&input["trigger"]), self.message.size.grown());
        let limit = self.limit.as_ref().filter(|_| !self.is_unfit).map(Limit::tokens);
        if is_early(how, tokens, limit) {
            let or = |tokens: Option<u64>, none: &str| tokens.map_or_else(|| none.into(), |tokens| tokens.to_string());
            out.event(Event::SumsUpEarly(format!(
                "claude: Claude Code precomputes its compaction (trigger {how}, context {} of a {} threshold); Boite makes \
                 no background copy of its own until it restarts",
                or(tokens, "unknown"),
                or(limit, "native"),
            )));
            return false;
        }
        let held = Held { request: id.into(), calls: vec![], sums_up: true, is_open: false };
        how == "auto" && self.message.entry.is_some() && self.holds(input, held)
    }

    fn holds(&mut self, input: &Value, held: Held) -> bool {
        let is_ours = self.has_copies && !input["agent_id"].is_string() && self.message.size.grown().is_some();
        let turn = self.turn.as_mut().filter(|turn| is_ours && !turn.interrupted && !turn.swaps);
        turn.map(|turn| {
            turn.foreground = None;
            turn.held = Some(held);
        })
        .is_some()
    }

    /// Where it waits, once the results of its calls came.
    pub(super) fn stand(&self) -> Option<Stand> {
        let held = self.turn.as_ref()?.held.as_ref().filter(|held| held.is_for_copy())?;
        let entry = self.message.entry.clone().filter(|_| self.message.has_heard(&held.calls))?;
        Some(Stand { entry, tokens: self.message.size.grown()?, sums_up: held.sums_up })
    }

    /// It is told to go on, or to stop for a copy. A prompt that it has not taken up would begin a turn of its own.
    pub(super) fn leaves(&mut self, for_copy: bool, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        let Some(Held { request: id, sums_up, .. }) = turn.held.take() else { return };
        turn.swaps = for_copy;
        if for_copy {
            turn.foreground = None;
        }
        // An answer alone does not end a turn that is about to sum up.
        if for_copy && (sums_up || !turn.waiting.is_empty()) {
            request(out, &json!({ "subtype": "interrupt", "cancel_queued": true }));
        }
        let answer = match (for_copy, sums_up) {
            (true, true) => json!({ "decision": "block" }),
            (true, false) => json!({ "continue": false, "stopReason": TAKEN }),
            (false, true) => self.wishes(),
            (false, false) => json!({}),
        };
        decide(&id, &answer, out);
    }
}

/// Whether it sums up long before it has to, beside its work. It does not do so yet (2.1.355).
fn is_early(how: &str, tokens: Option<u64>, limit: Option<u64>) -> bool {
    match how {
        "manual" => false,
        "auto" => tokens.zip(limit).is_some_and(|(tokens, limit)| tokens * 10 < limit * 9),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sums_up_early_below_nine_tenths_of_its_limit_or_for_another_reason() {
        let limit = Some(200_000);
        assert!(is_early("auto", Some(179_999), limit) && !is_early("auto", Some(180_000), limit));
        assert!(!is_early("auto", None, limit) && !is_early("auto", Some(10_000), None));
        assert!(!is_early("manual", Some(10_000), limit) && is_early("precompute", None, None));
    }
}
