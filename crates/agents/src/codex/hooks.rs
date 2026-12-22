//! What Codex says of the person's hooks.

use super::{Asked, Codex, text};
use crate::{Event, Out, hooks::ended};
use api::hooks::{Outcome, Ran};
use serde_json::{Value, json};

impl Codex {
    /// Codex runs none that nobody reviewed in it, and says so only when it is asked. A mochi goes without any.
    pub(super) fn list_hooks(&mut self, out: &mut Out) {
        if !self.session.bare && !self.session.mochi {
            self.rpc.ask(out, "hooks/list", json!({ "cwds": [self.session.cwd] }), Asked::Hooks);
        }
    }

    pub(super) fn hooks_listed(listed: &Value, out: &mut Out) {
        let folders = listed["data"].as_array().into_iter().flatten();
        for hook in folders.flat_map(|folder| folder["hooks"].as_array().into_iter().flatten()) {
            let why = match hook["trustStatus"].as_str() {
                _ if hook["enabled"] == false => continue,
                Some("untrusted") => "Codex does not run it until it is reviewed there.",
                Some("modified") => "It changed, and Codex does not run it until it is reviewed there again.",
                _ => continue,
            };
            out.event(Event::Hook(ran(hook, Outcome::Skipped, why.into())));
        }
    }

    pub(super) fn hook_ran(&mut self, run: &Value, in_turn: bool, out: &mut Out) {
        let outcome = match run["status"].as_str() {
            Some("completed") => Outcome::Ok,
            Some("failed") => Outcome::Failed,
            Some("blocked") => Outcome::Blocked,
            Some("stopped") => Outcome::Stopped,
            _ => return,
        };
        // What it gives the agent to read is no reason.
        let entries = run["entries"].as_array().into_iter().flatten().filter(|entry| entry["kind"] != "context");
        let said = entries.filter_map(|entry| entry["text"].as_str()).map(str::trim).filter(|text| !text.is_empty());
        let said = said.collect::<Vec<_>>().join("\n");
        // A call that was refused shows it itself.
        let ends = outcome == Outcome::Stopped || outcome == Outcome::Blocked && run["eventName"] == "userPromptSubmit";
        if in_turn && ends {
            self.turn.writing = None;
            out.event(ended(&text(&run["eventName"]), outcome, &said));
        }
        out.event(Event::Hook(ran(run, outcome, said)));
    }
}

fn ran(hook: &Value, outcome: Outcome, said: String) -> Ran {
    let message = Some(said).filter(|said| !said.is_empty() && outcome != Outcome::Ok);
    Ran { event: text(&hook["eventName"]), name: text(&hook["sourcePath"]), outcome, message }
}
