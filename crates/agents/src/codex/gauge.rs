//! How full the window of a conversation is, from what Codex counts. It sends an old count again whenever it likes, and
//! bills the requests that write a summary: neither says what the window holds.

use super::account::{Counts, counts};
use api::threads::Context;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How many sums are kept to know a count that comes again: those of a few turns.
const SEEN: usize = 32;
/// How many turns may still be counted after another one began.
const TURNS: usize = 8;

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Gauge {
    /// What the window held at the last count.
    size: Option<u64>,
    /// Codex made a summary and has not counted since. The rest is for this time only.
    is_lost: bool,
    /// What the window held before that.
    before: Option<u64>,
    /// Another process made that summary.
    is_elsewhere: bool,
    /// What the conversation had used by then, where that is known.
    billed: Option<u64>,
    /// The turns since the last summary. A late count of an older one is of what was summed up.
    turns: Option<Vec<String>>,
    /// A summary is being made.
    is_summing: bool,
    /// What is left after it.
    left: Option<u64>,
    /// What the conversation had used, each time that this changed.
    seen: Vec<u64>,
    total: Option<Counts>,
    /// The last count that looked like one [of the history](Gauge::take) although a request was billed.
    disguised: Option<(Counts, u64)>,
}

impl Gauge {
    pub(super) fn open(known: Option<&Context>) -> Self {
        let Some(known) = known else { return Self::default() };
        if known.pending != Some(true) {
            return Self { size: Some(known.tokens).filter(|tokens| *tokens > 0), ..Self::default() };
        }
        Self {
            is_lost: true,
            before: known.before,
            is_elsewhere: true,
            billed: known.billed,
            seen: known.billed.into_iter().collect(),
            ..Self::default()
        }
    }

    pub(super) fn turn(&mut self, id: &str) {
        // One that never came to its end is over too.
        (self.is_summing, self.left) = (false, None);
        if let Some(turns) = &mut self.turns {
            turns.push(id.into());
            if turns.len() > TURNS {
                turns.remove(0);
            }
        }
    }

    pub(super) fn summing(&mut self) {
        self.is_summing = true;
    }

    /// What the window held before the summary and what it holds now, as far as Codex counted.
    pub(super) fn summed(&mut self, turn: Option<&str>) -> (Option<u64>, Option<u64>) {
        let (before, after) = (self.size, self.left.take());
        self.is_summing = false;
        self.before = before.or(self.before).filter(|_| after.is_none());
        (self.size, self.is_lost, self.is_elsewhere) = (after, after.is_none(), false);
        self.turns = Some(turn.map(String::from).into_iter().collect());
        (before, after)
    }

    /// What the conversation has used, while nothing says how full it is. The next process knows an old count by it.
    pub(super) fn billed(&self) -> Option<u64> {
        self.seen.last().copied().filter(|_| self.is_lost)
    }

    /// What is in the window, unless this count does not say so.
    ///
    /// After a summary Codex estimates what is left. That estimate has no request in it, and adds nothing to the total.
    pub(super) fn take(&mut self, usage: &Value, turn: Option<&str>) -> Option<u64> {
        let last = counts(&usage["last"]);
        let total = usage["total"].is_object().then(|| counts(&usage["total"]));
        let tokens = usage["last"]["totalTokens"].as_u64().unwrap_or(last[0] + last[3]);
        if tokens == 0 {
            return None;
        }
        let is_billed = total.zip(self.total).is_some_and(|(new, old)| new != old);
        let sum = total.map(|total| total.iter().sum::<u64>());
        let place = sum.and_then(|sum| self.seen.iter().position(|seen| *seen == sum));
        let is_new = sum.filter(|_| !self.seen.is_empty()).map(|_| place.is_none());
        let is_older = place.is_some_and(|place| place + 1 < self.seen.len());
        if let (Some(sum), None) = (sum, place) {
            self.seen.push(sum);
            if self.seen.len() > SEEN {
                self.seen.remove(0);
            }
        }
        let is_empty = last == Counts::default();
        if is_empty && is_billed {
            self.disguised = total.map(|total| (total, tokens));
        }
        let is_disguised = total.is_some() && self.disguised == total.map(|total| (total, tokens));
        let is_estimate = is_empty && !is_billed && !is_disguised;
        self.total = total.or(self.total);

        let is_past = self.turns.as_ref().zip(turn).is_some_and(|(turns, turn)| !turns.iter().any(|it| it == turn));
        if is_older || is_past {
            return None;
        }
        let counts_now =
            is_estimate && (!self.is_elsewhere || self.is_summing && (sum.is_none() || sum != self.billed));
        if self.is_lost && !counts_now {
            let is_again = match (is_new, self.before) {
                (Some(is_new), _) => !is_new,
                (None, Some(before)) if total.is_some() => tokens >= before,
                (None, before) => before == Some(tokens),
            };
            if is_again {
                return None;
            }
        }
        if self.is_summing {
            // The summary ends with it: until then, the size is still that of before.
            self.left = is_estimate.then_some(tokens).or(self.left);
            return self.left.filter(|_| is_estimate);
        }
        (self.size, self.is_lost, self.is_elsewhere) = (Some(tokens), false, false);
        Some(tokens)
    }
}
