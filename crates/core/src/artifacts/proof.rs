//! A proof quotes a line that a command of the conversation really printed, and says what that does not prove.

use crate::{
    error::{Error, Result},
    messages,
    store::View,
};
use api::{
    MessageId,
    artifacts::ProveParams,
    messages::{Part, Text, Tool, ToolStatus},
};
use serde_json::{Map, Value, json};

/// How long a quoted line and the words beside it may be.
const LONGEST: usize = 1000;

/// The proof of a line: from the message that is named, else from the last one with a command that printed it.
pub fn find(view: &View, asked: &ProveParams) -> Result<Part> {
    let line = asked.line.trim();
    if line.is_empty() || asked.line.chars().count() > LONGEST || asked.line.contains(['\r', '\n']) {
        return invalid("line", "expected one output line of 1 to 1000 characters");
    }
    let unchecked = asked.unchecked.trim();
    if unchecked.is_empty() || asked.unchecked.chars().count() > LONGEST {
        return invalid("unchecked", "expected 1 to 1000 characters describing what remains unchecked");
    }
    if let Some(id) = asked.message_id {
        let calls = messages::ended(view, messages::seq(view, asked.thread_id, id)?)?;
        let mut printed = calls.iter().filter_map(|call| Some((call, printed(call, line)?)));
        return match (printed.next(), printed.next()) {
            (Some((call, command)), None) => Ok(part(id, call, &command, line, unchecked)),
            _ => invalid("line", "expected a line from exactly one completed command in this message"),
        };
    }
    let newest = "SELECT seq, id FROM messages WHERE thread = ?1 ORDER BY seq DESC";
    for (seq, id) in view.all(newest, [asked.thread_id], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let calls = messages::ended(view, seq)?;
        if let Some((call, command)) = calls.iter().rev().find_map(|call| Some((call, printed(call, line)?))) {
            return Ok(part(id, call, &command, line, unchecked));
        }
    }
    let searched = "every completed command of its messages was searched, the running turn included";
    invalid("line", &format!("no tool output of this thread has the line {}; {searched}", json!(line)))
}

pub fn invalid<T>(field: &str, expected: &str) -> Result<T> {
    Err(Error::Wrong(format!("artifacts.prove.{field}: {expected}"), json!({ "field": field })))
}

/// The command of a call that printed a line.
fn printed(call: &Tool, line: &str) -> Option<String> {
    if !call.output.as_ref()?.lines().any(|printed| printed.trim() == line) {
        return None;
    }
    let command = match call.input.get("command").or_else(|| call.input.get("cmd"))? {
        Value::String(command) => command.trim().to_string(),
        Value::Array(words) if words.iter().all(Value::is_string) => json!(words).to_string(),
        _ => return None,
    };
    Some(command).filter(|command| !matches!(&**command, "" | "[]"))
}

fn part(message_id: MessageId, call: &Tool, command: &str, line: &str, unchecked: &str) -> Part {
    let failed = call.status == ToolStatus::Error || call.exit_code.is_some_and(|code| code != 0);
    let mut source = json!({
        "messageId": message_id, "toolId": call.tool_id, "status": if failed { "error" } else { "done" },
    });
    if let Some(code) = call.exit_code {
        source["exitCode"] = code.into();
    }
    // Longer than any run of backticks it holds.
    let runs = [command, line].into_iter().flat_map(|text| text.split(|letter| letter != '`')).map(str::len);
    let fence = "`".repeat(runs.max().map_or(3, |run| (run + 1).max(3)));
    let text = format!("{fence}\n{command}\n{line}\n{fence}\n\n{unchecked}");
    let more = Map::from_iter([("proof".into(), true.into()), ("proofSource".into(), source)]);
    Part::Text(Text { text, more, ..Text::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proof_is_a_whole_line_of_a_command() {
        let call = |input: Value, output: &str| Tool { input, output: Some(output.into()), ..Tool::default() };
        let command = json!({ "command": " cargo test " });
        for (call, line, wanted) in [
            (call(command.clone(), "one\r\n  5 passed  \r\nthree"), "5 passed", Some("cargo test")),
            (call(json!({ "cmd": ["cargo", "test"] }), "5 passed"), "5 passed", Some(r#"["cargo","test"]"#)),
            (call(command, "15 passed"), "5 passed", None),
            (call(json!({ "path": "a.txt" }), "5 passed"), "5 passed", None),
            (call(json!({ "command": [] }), "5 passed"), "5 passed", None),
        ] {
            assert_eq!(printed(&call, line).as_deref(), wanted, "{call:?}");
        }
    }

    #[test]
    fn a_quote_is_never_ended_by_what_it_quotes() {
        let call = Tool { exit_code: Some(1), status: ToolStatus::Done, ..Tool::default() };
        for (command, line, start) in [("ls", "a", "```\nls\na\n```\n\nx"), ("echo '````'", "````", "`````\necho")] {
            let Part::Text(Text { text, more, .. }) = part(MessageId::new(), &call, command, line, "x") else {
                panic!()
            };
            assert!(text.starts_with(start), "{text}");
            assert_eq!(
                (&more["proofSource"]["status"], &more["proofSource"]["exitCode"]),
                (&json!("error"), &json!(1))
            );
        }
    }
}
