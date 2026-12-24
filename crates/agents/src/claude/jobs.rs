//! The jobs it keeps in its own process, which end with it: what `CronCreate` and `/loop` schedule. It lists them all as
//! it ends an answer. What its calls change until then is followed here, for it may be gone before.

use super::Claude;
use crate::{
    Event, Out,
    read::{list, string, words},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Jobs {
    /// As it lists them.
    known: Vec<Value>,
    /// What the calls that have no result yet asked for.
    calls: BTreeMap<String, Value>,
    /// One was called for since the last list.
    pub is_unsure: bool,
}

impl Claude {
    /// All of them, as it says itself.
    pub(super) fn lists_jobs(&mut self, input: &Value, out: &mut Out) {
        self.jobs = Jobs { known: list(&input["session_crons"]).cloned().collect(), ..Jobs::default() };
        // A wake that is not listed any more came, or was taken back.
        self.wakes.retain(|wake| self.jobs.known.iter().any(|job| is_of(job, wake)));
        self.tells_jobs(out);
    }

    /// Follows what it calls, itself or through an agent of its own.
    pub(super) fn schedules(&mut self, line: &Value, out: &mut Out) {
        for block in list(&line["message"]["content"]) {
            if block["type"] == "tool_use" && ["CronCreate", "CronDelete"].contains(&words(&block["name"])) {
                self.jobs.is_unsure = true;
                self.jobs.calls.insert(words(&block["id"]).into(), block["input"].clone());
            }
            let Some(asked) = self.jobs.calls.remove(words(&block["tool_use_id"])) else { continue };
            let done = &line["tool_use_result"];
            let Some(id) = done["id"].as_str().filter(|_| block["is_error"] != true) else { continue };
            self.jobs.known.retain(|job| job["id"] != id);
            // One that outlives the process is no loss. The answer may leave that out, and then the call says it.
            let outlives = done["durable"].as_bool().unwrap_or(asked["durable"] == true);
            if let Some(prompt) = asked["prompt"].as_str().filter(|_| !outlives && done["recurring"].is_boolean()) {
                self.jobs.known.push(json!({ "id": id, "prompt": prompt, "recurring": done["recurring"] }));
            }
            self.tells_jobs(out);
        }
    }

    fn tells_jobs(&self, out: &mut Out) {
        let jobs = self.jobs.known.iter().filter(|job| !self.wakes.iter().any(|wake| is_of(job, wake)));
        out.event(Event::Jobs(jobs.filter_map(|job| string(&job["prompt"])).collect()));
    }
}

/// Whether a job is that call of `ScheduleWakeup`, for which the core has a timer. The program cuts its prompt when it is
/// long, and says how much is left out.
fn is_of(job: &Value, wake: &str) -> bool {
    let prompt = words(&job["prompt"]);
    let start = prompt.rsplit_once("\u{2026} [+").map_or(prompt, |(start, _)| start);
    job["recurring"] != true && (wake == prompt || (start != prompt && wake.starts_with(start)))
}
