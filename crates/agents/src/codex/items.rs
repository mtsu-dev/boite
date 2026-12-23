//! What Codex does in a turn, as the parts of a message: text, reasoning, cards, tasks.

use super::{Codex, State, agents, asks::options};
use crate::{
    Background, Event, Out,
    read::{list, text, words},
};
use api::{
    messages::{Part, Tool, ToolStatus, Trigger},
    threads::{BackgroundKind, BackgroundState, Phase},
};
use serde_json::{Value, json};

impl Codex {
    pub(super) fn item(&mut self, method: &str, params: &Value, out: &mut Out) {
        let (id, delta, item) = (text(&params["itemId"]), text(&params["delta"]), &params["item"]);
        match method {
            // The card says it.
            "item/agentMessage/delta" if self.turn.asked.contains(&id) => {}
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

    /// Whether an item is a question that Codex does not wait for: it hears the answer as a prompt, or in this turn.
    fn asks(&mut self, item: &Value, out: &mut Out) -> bool {
        let is_question = item["type"] == "agentMessage" && item["delivery"] == "async";
        if is_question && self.turn.asked.insert(text(&item["id"])) {
            self.turn.writing.stop();
            for asked in list(&item["questions"]) {
                let text = words(&asked["title"]).trim().to_string();
                if !text.is_empty() {
                    out.event(Event::Question { text, options: options(asked) });
                }
            }
        }
        is_question
    }

    fn item_started(&mut self, item: &Value, out: &mut Out) {
        if self.asks(item, out) {
            return;
        }
        let phase = match item["type"].as_str() {
            Some("reasoning") => {
                self.turn.writing.stop();
                Phase::Thinking
            }
            Some("agentMessage") => Phase::Working,
            Some("contextCompaction") => {
                self.gauge.summing();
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
        if self.asks(item, out) {
            return;
        }
        match item["type"].as_str() {
            // The others came word by word.
            Some("agentMessage") if self.turn.spoken != id => {
                out.event(self.turn.writing.more(false, id, text(&item["text"])));
            }
            Some("contextCompaction") => {
                let turn = if let State::Running(turn) = &self.state { Some(&**turn) } else { None };
                let (pre_tokens, post_tokens) = self.gauge.summed(turn);
                let summary = Part::Compaction {
                    trigger: if self.turn.is_compaction { Trigger::Manual } else { Trigger::Auto },
                    pre_tokens,
                    post_tokens,
                    summary: None,
                    background: None,
                };
                self.turn.writing.stop();
                out.event(Event::part(summary));
                out.events.extend(self.gauge.billed().map(Event::Billed));
            }
            _ => {
                let Some(tool) = card(item, true) else { return };
                self.turn.commands.remove(&id);
                out.event(Event::tool(tool));
                out.event(Event::phase(Phase::Waiting));
            }
        }
    }

    /// A command that outlived its turn is over.
    pub(super) fn ended_beside(&self, item: &Value, out: &mut Out) {
        let state = match card(item, true).map(|card| card.status) {
            Some(ToolStatus::Done) => BackgroundState::Completed,
            Some(ToolStatus::Denied) => BackgroundState::Cancelled,
            _ => BackgroundState::Error,
        };
        out.event(Event::Over { id: text(&item["id"]), state });
        self.background(out);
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
        "collabAgentToolCall" => {
            let (action, prompt, model) = (&item["tool"], &item["prompt"], &item["model"]);
            let input = json!({ "action": action, "agents": agents::named(item), "prompt": prompt, "model": model });
            ("Agent".into(), input, shown(&item["agentsStates"]))
        }
        "subAgentActivity" => ("Agent".into(), json!({ "action": item["kind"], "agent": item["agentPath"] }), None),
        "sleep" => ("Sleep".into(), json!({ "durationMs": item["durationMs"] }), None),
        _ => return None,
    };
    let status = match item["status"].as_str() {
        Some("completed") => ToolStatus::Done,
        Some("failed") => ToolStatus::Error,
        Some("declined") => ToolStatus::Denied,
        // A pause has no status, and what an agent did is over once it is told.
        None if is_over || item["type"] == "subAgentActivity" => ToolStatus::Done,
        _ => ToolStatus::Running,
    };
    let exit_code = item["exitCode"].as_i64().and_then(|code| code.try_into().ok());
    let (tool_id, native_agents) = (text(&item["id"]), agents::told(item));
    Some(Tool { tool_id, name, input, output, status, exit_code, native_agents, ..Tool::default() })
}
