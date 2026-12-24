//! What Claude Code says of the person's hooks, and what it asks through [ours](OURS).

use super::{Claude, pictures};
use crate::{Event, Out, hooks::ended, read::words};
use api::{
    hooks::{Outcome, Ran},
    threads::PermissionMode,
};
use serde_json::{Value, json};

/// A hook that asks Boite rather than a command. The program runs it even where those of the person are off.
pub(super) struct Hook {
    event: &'static str,
    /// The seconds that it waits for an answer.
    timeout: u32,
}

/// All the calls of an answer ended, it sums up its conversation, or it is about to end its answer. The first two may
/// wait for a [copy](super::steps), which has 300 s.
pub(super) const OURS: [Hook; 3] = [
    Hook { event: "PostToolBatch", timeout: 330 },
    Hook { event: "PreCompact", timeout: 330 },
    Hook { event: "Stop", timeout: 60 },
];

impl Hook {
    pub(super) fn asked(&self) -> (String, Value) {
        let ours = json!([{ "hookCallbackIds": [self.event], "timeout": self.timeout }]);
        (self.event.into(), ours)
    }
}

impl Claude {
    /// It runs one of ours, and waits for the answer. `None` when the core has yet to say.
    pub(super) fn hooked(&mut self, id: &str, event: &str, input: &Value, out: &mut Out) -> Option<Value> {
        Some(match event {
            "PostToolBatch" if self.stops_by(id, input) => return None,
            "PreCompact" if self.is_full(id, input, out) => return None,
            // What a person wrote after `/compact` counts for more.
            "PreCompact" if words(&input["custom_instructions"]).trim().is_empty() => self.wishes(),
            "Stop" => {
                self.lists_jobs(input, out);
                if self.misses_a_picture(input) {
                    json!({ "decision": "block", "reason": pictures::TOLD })
                } else {
                    json!({})
                }
            }
            _ => json!({}),
        })
    }

    /// What a summary has to keep.
    pub(super) fn wishes(&self) -> Value {
        self.focus.as_ref().map_or(json!({}), |focus| json!({ "systemMessage": focus }))
    }

    /// Whether the answer it is about to end shows one that nobody would see. It hears so once in a turn.
    fn misses_a_picture(&mut self, input: &Value) -> bool {
        let (Some(turn), Some(cwd)) = (&mut self.turn, &self.pictures_from) else { return false };
        let is_missing = !(turn.interrupted || turn.missed_a_picture)
            && self.mode != PermissionMode::Plan
            && input["stop_hook_active"] != true
            && pictures::is_outside(words(&input["last_assistant_message"]), cwd);
        turn.missed_a_picture |= is_missing;
        is_missing
    }
}

/// One has run. It refuses with the exit code 2, or in the JSON it writes, which can also stop the turn.
pub(super) fn ran(line: &Value) -> Ran {
    let text = |name: &str| line[name].as_str().unwrap_or_default().trim();
    let told: Value = serde_json::from_str(text("stdout")).unwrap_or_default();
    let (asked, none, cancelled) = (&told["hookSpecificOutput"], &Value::Null, json!("cancelled before it answered"));
    let (outcome, reason) = match line["outcome"].as_str() {
        Some("cancelled") => (Outcome::Failed, &cancelled),
        _ if line["exit_code"] == 2 => (Outcome::Blocked, none),
        Some("error") => (Outcome::Failed, none),
        _ if told["continue"] == false => (Outcome::Stopped, &told["stopReason"]),
        _ if told["decision"] == "block" => (Outcome::Blocked, &told["reason"]),
        _ if asked["permissionDecision"] == "deny" => (Outcome::Blocked, &asked["permissionDecisionReason"]),
        _ if asked["decision"]["behavior"] == "deny" => (Outcome::Blocked, &asked["decision"]["message"]),
        _ => (Outcome::Ok, none),
    };
    let said = [reason.as_str().unwrap_or_default().trim(), text("stderr"), text("output")];
    let message = said.into_iter().find(|said| !said.is_empty() && outcome != Outcome::Ok).map(String::from);
    Ran { event: text("hook_event").into(), name: text("hook_name").into(), outcome, message }
}

/// What it writes when one ends the turn: `<event> operation blocked by hook:`, the command in brackets, the reason, then
/// the prompt that was refused. The command means nothing in a conversation.
pub(super) fn end(content: &str) -> Event {
    let (event, said) = content.trim().split_once(" operation blocked by hook:").unwrap_or(("Stop", content));
    let said = said.split("\n\nOriginal prompt:").next().unwrap_or_default().trim();
    let first = said.lines().next().unwrap_or_default();
    let command = first.starts_with('[').then(|| first.rfind("]:")).flatten().map_or(0, |end| end + 2);
    let outcome = if event == "UserPromptSubmit" { Outcome::Blocked } else { Outcome::Stopped };
    ended(event, outcome, &said[command..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PartEvent;
    use api::messages::Part;
    use serde_json::json;

    #[test]
    fn a_hook_refuses_by_its_code_or_by_what_it_writes() {
        let of = |outcome: &str, code: i32, stdout: Value, stderr: &str| {
            let stdout = if stdout.is_null() { String::new() } else { stdout.to_string() };
            let ran = ran(&json!({ "hook_event": "Stop", "hook_name": "Stop", "outcome": outcome, "exit_code": code,
                "stdout": stdout, "stderr": stderr, "output": "" }));
            (ran.outcome, ran.message)
        };
        let said = |outcome, message: &str| (outcome, Some(message.to_string()));
        assert_eq!(of("success", 0, json!({ "systemMessage": "hi" }), "a word"), (Outcome::Ok, None));
        assert_eq!(of("error", 2, Value::Null, "no bash here\n"), said(Outcome::Blocked, "no bash here"));
        assert_eq!(of("error", 1, Value::Null, "it broke"), said(Outcome::Failed, "it broke"));
        assert_eq!(of("cancelled", 0, Value::Null, ""), said(Outcome::Failed, "cancelled before it answered"));
        assert_eq!(of("error", 1, Value::Null, ""), (Outcome::Failed, None));
        let deny = json!({ "permissionDecision": "deny", "permissionDecisionReason": "not in this repository" });
        let deny = of("success", 0, json!({ "hookSpecificOutput": deny }), "");
        assert_eq!(deny, said(Outcome::Blocked, "not in this repository"));
        let stop = of("success", 0, json!({ "continue": false, "stopReason": "budget spent" }), "");
        assert_eq!(stop, said(Outcome::Stopped, "budget spent"));
    }

    #[test]
    fn the_end_of_a_turn_keeps_the_reason_and_not_the_command() {
        let of = |content| {
            let Event::Part(part) = end(content) else { panic!("a part") };
            let PartEvent(Part::Hook { event, outcome, message }) = *part else { panic!("a hook") };
            (event, outcome, message)
        };
        let refused = "UserPromptSubmit operation blocked by hook:\n[sh -c 'a[0]']: not now\n\nOriginal prompt: hi";
        assert_eq!(of(refused), ("UserPromptSubmit".into(), Outcome::Blocked, "not now".into()));
        assert_eq!(of("Stop operation blocked by hook: red"), ("Stop".into(), Outcome::Stopped, "red".into()));
        assert_eq!(of("something else"), ("Stop".into(), Outcome::Stopped, "something else".into()));
    }
}
