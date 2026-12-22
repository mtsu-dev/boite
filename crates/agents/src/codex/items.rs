//! What Codex does in a turn, as the parts of a message: text, reasoning, cards, tasks.

use super::{Codex, text};
use crate::{Background, Event, Out, PartEvent};
use api::{
    messages::{Part, Tool, ToolStatus, Trigger},
    threads::{BackgroundKind, Phase, Task, TaskStatus},
};
use serde_json::{Value, json};

impl Codex {
    pub(super) fn item(&mut self, method: &str, params: &Value, out: &mut Out) {
        let (id, delta, item) = (text(&params["itemId"]), text(&params["delta"]), &params["item"]);
        match method {
            "item/agentMessage/delta" => {
                self.turn.spoken.clone_from(&id);
                self.write(false, id, delta, out);
            }
            "item/reasoning/summaryTextDelta" => {
                self.write(true, format!("{id} summary {}", params["summaryIndex"]), delta, out);
            }
            "item/reasoning/textDelta" => self.write(true, format!("{id} {}", params["contentIndex"]), delta, out),
            "item/commandExecution/outputDelta" => out.event(Event::Output { tool_id: id, text: delta }),
            "item/started" => self.item_started(item, out),
            "item/completed" => self.item_completed(item, out),
            _ => {}
        }
    }

    /// Two pieces in a row, with nothing between them, are two paragraphs.
    fn write(&mut self, thinking: bool, piece: String, mut text: String, out: &mut Out) {
        if self.turn.writing.as_ref().is_some_and(|(before, last)| *before == thinking && *last != piece) {
            text.insert_str(0, "\n\n");
        }
        self.turn.writing = Some((thinking, piece));
        out.event(if thinking { Event::Thinking(text) } else { Event::Text(text) });
    }

    fn item_started(&mut self, item: &Value, out: &mut Out) {
        let phase = match item["type"].as_str() {
            Some("reasoning") => {
                self.turn.writing = None;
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
                self.turn.writing = None;
                out.event(Event::Tool(Box::new(tool)));
                Phase::Tool
            }
        };
        out.event(Event::Progress { phase, detail: None });
    }

    fn item_completed(&mut self, item: &Value, out: &mut Out) {
        let id = text(&item["id"]);
        match item["type"].as_str() {
            // The others came word by word.
            Some("agentMessage") if self.turn.spoken != id => self.write(false, id, text(&item["text"]), out),
            Some("contextCompaction") => {
                let before = self.turn.compacting.take().filter(|tokens| *tokens > 0);
                let summary = Part::Compaction {
                    trigger: if self.turn.is_compaction { Trigger::Manual } else { Trigger::Auto },
                    pre_tokens: before,
                    post_tokens: Some(self.context).filter(|after| before.is_some_and(|before| before != *after)),
                    summary: None,
                };
                self.turn.writing = None;
                out.event(Event::Part(Box::new(PartEvent(summary))));
            }
            _ => {
                let Some(tool) = card(item, true) else { return };
                self.turn.commands.remove(&id);
                out.event(Event::Tool(Box::new(tool)));
                out.event(Event::Progress { phase: Phase::Waiting, detail: None });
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
        _ => return None,
    };
    let status = match item["status"].as_str() {
        Some("completed") => ToolStatus::Done,
        Some("failed") => ToolStatus::Error,
        Some("declined") => ToolStatus::Denied,
        // A pause has no status.
        None if is_over => ToolStatus::Done,
        _ => ToolStatus::Running,
    };
    let exit_code = item["exitCode"].as_i64().and_then(|code| code.try_into().ok());
    Some(Tool { tool_id: text(&item["id"]), name, input, output, status, exit_code, ..Tool::default() })
}

pub(super) fn tasks(plan: &Value) -> Vec<Task> {
    let task = |(index, step): (usize, &Value)| Task {
        id: index.to_string(),
        text: text(&step["step"]),
        status: match step["status"].as_str() {
            Some("completed") => TaskStatus::Completed,
            Some("inProgress") => TaskStatus::InProgress,
            _ => TaskStatus::Pending,
        },
    };
    plan.as_array().into_iter().flatten().enumerate().map(task).collect()
}
