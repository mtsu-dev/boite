//! What Claude Code says of the person's hooks.

use crate::{Event, hooks::ended};
use api::hooks::{Outcome, Ran};
use serde_json::Value;

/// One has run. It refuses with the exit code 2, or in the JSON it writes, which can also stop the turn.
pub(super) fn ran(line: &Value) -> Ran {
    let text = |name: &str| line[name].as_str().unwrap_or_default().trim();
    let told: Value = serde_json::from_str(text("stdout")).unwrap_or_default();
    let (asked, none) = (&told["hookSpecificOutput"], &Value::Null);
    let (outcome, reason) = match line["outcome"].as_str() {
        _ if line["exit_code"] == 2 => (Outcome::Blocked, none),
        Some("error" | "cancelled") => (Outcome::Failed, none),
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
        assert_eq!(of("cancelled", 0, Value::Null, ""), (Outcome::Failed, None));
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
