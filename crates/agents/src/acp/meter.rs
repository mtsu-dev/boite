//! What a turn used and cost, and the summaries of the conversation, as an agent tells them.

use super::Acp;
use crate::{Event, Out, read::words};
use api::{threads::Phase, turns::Usage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Meter {
    usage: Usage,
    /// What the conversation cost so far in dollars, when the agent said it.
    total: Option<f64>,
    /// The same, before this turn.
    before: f64,
    /// `before` is what the journal knows, and not the agent.
    guessed: bool,
    /// It said a cost during this turn. An older one says nothing of this one.
    costed: bool,
    compacting: BTreeSet<String>,
    compacted: BTreeSet<String>,
}

impl Meter {
    /// A turn begins. `spent` is what the journal knows of a conversation that another process led before.
    pub fn begin(&mut self, spent: Option<f64>) {
        self.usage = Usage::default();
        self.guessed = self.total.is_none() && spent.is_some_and(|spent| spent > 0.0);
        self.before = self.total.or(spent).unwrap_or_default();
        self.compacting.clear();
        self.costed = false;
    }

    pub fn is_compacting(&self) -> bool {
        !self.compacting.is_empty()
    }

    pub fn costs(&mut self, cost: &Value) {
        let amount = cost["amount"].as_f64().filter(|amount| amount.is_finite() && *amount >= 0.0);
        if let Some(amount) = amount.filter(|_| cost["currency"] == "USD") {
            (self.total, self.costed) = (Some(amount), true);
        }
    }

    /// What the answer to a prompt says of its tokens. Several prompts can be one turn.
    pub fn spend(&mut self, told: &Value, out: &mut Out) {
        let count = |name: &str| told[name].as_u64().unwrap_or_default();
        let usage = &mut self.usage;
        let before = usage.cost_usd_equivalent;
        usage.input_tokens += count("inputTokens");
        usage.output_tokens += count("outputTokens");
        usage.cache_read_tokens += count("cachedReadTokens");
        usage.cache_write_tokens += count("cachedWriteTokens");
        // A total below what there was before is that of a conversation that began again.
        let began_again = self.total.is_some_and(|total| total < self.before);
        usage.cost_usd_equivalent =
            self.total.filter(|_| self.costed).map(|total| if began_again { total } else { total - self.before });
        // Some say at once what the prompt cost.
        if let Some(cost) = told["cost"].as_f64() {
            usage.cost_usd_equivalent = Some(before.unwrap_or_default() + cost);
        }
        if began_again && self.guessed {
            out.event(Event::CountsAnew);
        }
        if *usage != Usage::default() {
            out.event(Event::Usage(*usage));
        }
    }
}

impl Acp {
    /// `compaction_update`: gives why it failed when it did.
    pub(super) fn compaction(&mut self, told: &Value, out: &mut Out) -> Option<String> {
        let (id, status) = (words(&told["compactionId"]).to_string(), words(&told["status"]));
        let error = told["error"].as_str().map(String::from);
        match status {
            "in_progress" => {
                self.meter.compacting.insert(id);
            }
            "completed" => {
                self.meter.compacting.remove(&id);
                if self.meter.compacted.insert(id) {
                    out.event(Event::Emptied);
                }
            }
            "failed" | "cancelled" => {
                self.meter.compacting.remove(&id);
            }
            _ => return None,
        }
        let phase = if self.meter.is_compacting() { Phase::Compacting } else { Phase::Working };
        out.event(Event::Progress { phase, detail: error.clone() });
        (status == "failed").then(|| error.unwrap_or_else(|| "the compaction failed".into()))
    }
}
