//! What Codex does in a turn, as the parts of a message: text, reasoning, cards, tasks.

use super::{Codex, inside};
use crate::{Background, Event, Out, read::text};
use api::{
    messages::{Part, Tool, ToolStatus, Trigger},
    threads::{BackgroundKind, Phase},
};
use serde_json::{Value, json};

impl Codex {
    pub(super) fn item(&mut self, method: &str, params: &Value, out: &mut Out) {
        let (id, delta, item) = (text(&params["itemId"]), text(&params["delta"]), &params["item"]);
        match method {
            "item/agentMessage/delta" => {
                self.turn.spoken.clone_from(&id);
                out.event(self.turn.writing.more(false, id, delta));
            }
            "item/reasoning/summaryTextDelta" => {
                let piece = format!("{id} summary {}", params["summaryIndex"]);
                out.event(self.turn.writing.more(true, piece, delta));
            }
            "item/reasoning/textDelta" => {
                out.event(self.turn.writing.more(true, format!("{id} {}", params["contentIndex"]), delta));
            }
            "item/commandExecution/outputDelta" => out.event(Event::Output { tool_id: id, text: delta }),
            "item/started" => self.item_started(item, out),
            "item/completed" => self.item_completed(item, out),
            _ => {}
        }
    }

    fn item_started(&mut self, item: &Value, out: &mut Out) {
        let phase = match item["type"].as_str() {
            Some("reasoning") => {
                self.turn.writing.stop();
                Phase::Thinking
            }
            Some("agentMessage") => Phase::Working,
            Some("contextCompaction") => {
                self.turn.compacting = Some(self.context);
                Phase::Compacting
            }
            _ => {
                let Some(tool) = card(item, false) else { return };
                if let Some(command) = item["command"].as_str() {
                    self.turn.commands.insert(tool.tool_id.clone(), command.into());
                }
                self.turn.writing.stop();
                out.event(Event::tool(tool));
                Phase::Tool
            }
        };
        out.event(Event::phase(phase));
    }

    fn item_completed(&mut self, item: &Value, out: &mut Out) {
        let id = text(&item["id"]);
        match item["type"].as_str() {
            // The others came word by word.
            Some("agentMessage") if self.turn.spoken != id => {
                out.event(self.turn.writing.more(false, id, text(&item["text"])));
            }
            Some("contextCompaction") => {
                let before = self.turn.compacting.take().filter(|tokens| *tokens > 0);
                let summary = Part::Compaction {
                    trigger: if self.turn.is_compaction { Trigger::Manual } else { Trigger::Auto },
                    pre_tokens: before,
                    post_tokens: Some(self.context).filter(|after| before.is_some_and(|before| before != *after)),
                    summary: None,
                };
                self.turn.writing.stop();
                out.event(Event::part(summary));
            }
            _ => {
                let Some(tool) = card(item, true) else { return };
                self.turn.commands.remove(&id);
                out.event(Event::tool(tool));
                out.event(Event::phase(Phase::Waiting));
            }
        }
    }

    pub(super) fn background(&self, out: &mut Out) {
        let left = self.left.iter().map(|(id, command)| Background {
            id: id.clone(),
            kind: BackgroundKind::Shell,
            description: command.clone(),
            tool_id: Some(id.clone()),
        });
        out.event(Event::Background(left.collect()));
    }
}

/// The card of a call, under the names the app draws.
pub(super) fn card(item: &Value, is_over: bool) -> Option<Tool> {
    // What a tool returned: text as it is, anything else as JSON.
    let shown = |value: &Value| match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    };
    let named = |usual: &str| item["tool"].as_str().unwrap_or(usual).to_string();
    let (name, input, output) = match item["type"].as_str()? {
        "commandExecution" => {
            ("Bash".into(), json!({ "command": item["command"], "cwd": item["cwd"] }), shown(&item["aggregatedOutput"]))
        }
        "fileChange" => ("ApplyPatch".into(), json!({ "changes": item["changes"] }), None),
        "mcpToolCall" => {
            let output = shown(&item["error"]["message"]).or_else(|| shown(&item["result"]));
            (named("mcp"), item["arguments"].clone(), output)
        }
        "dynamicToolCall" => (named("tool"), item["arguments"].clone(), shown(&item["contentItems"])),
        "sleep" => ("Sleep".into(), json!({ "durationMs": item["durationMs"] }), None),
        "collabAgentToolCall" | "subAgentActivity" => return Some(inside::card(item, is_over)),
        _ => return None,
    };
    let status = status(item, is_over);
    let exit_code = item["exitCode"].as_i64().and_then(|code| code.try_into().ok());
    Some(Tool { tool_id: text(&item["id"]), name, input, output, status, exit_code, ..Tool::default() })
}

pub(super) fn status(item: &Value, is_over: bool) -> ToolStatus {
    match item["status"].as_str() {
        Some("completed") => ToolStatus::Done,
        Some("failed") => ToolStatus::Error,
        Some("declined") => ToolStatus::Denied,
        // A pause has no status.
        None if is_over => ToolStatus::Done,
        _ => ToolStatus::Running,
    }
}
