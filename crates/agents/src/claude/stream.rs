//! What Claude Code writes, turned into events.
//!
//! The answer comes twice: in pieces as the model writes it (`stream_event`), then whole, a block at a time
//! (`assistant`). The pieces are what is shown, and the whole gives the input of the calls.

use super::{Claude, Turn, failure, hooks, models};
use crate::{
    Background, Cached, Event, Out, Outcome,
    read::{list, string, words},
};
use api::{
    messages::{Document, Part, Tool, ToolStatus, Trigger},
    threads::{BackgroundKind, BackgroundState, Command, Phase},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// How a model's name ends when it has its larger window. The API's name for it does not.
const LARGE: &str = "[1m]";

/// The answer to one request, while it comes in pieces.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Message {
    id: String,
    /// The calls it writes, by the index of their block.
    calls: BTreeMap<u64, String>,
}

impl Claude {
    pub(super) fn read(&mut self, line: &Value, out: &mut Out) {
        // What a subagent says is no part of the answer.
        if line["parent_tool_use_id"].is_string() {
            return;
        }
        let kind = words(&line["type"]);
        // Those that its session keeps, and that another process can go back to.
        let kept = matches!(kind, "assistant" | "user") || line["subtype"] == "compact_boundary";
        if let Some(turn) = self.turn.as_mut().filter(|_| kept) {
            turn.last = string(&line["uuid"]).or(turn.last.take());
        }
        match kind {
            "system" => self.system(line, out),
            "stream_event" => self.piece(&line["event"], out),
            "assistant" => self.whole(line, out),
            "user" => self.results(line, out),
            "result" => self.result(line, out),
            "control_request" => self.asked(line, out),
            "control_cancel_request" => self.withdrawn(words(&line["request_id"]), out),
            "control_response" => {
                let response = &line["response"];
                commands(&response["response"]["commands"], out);
                if let Some(rows) = response["response"]["models"].as_array() {
                    out.event(Event::Models(models::listed(rows)));
                }
                // It could not take the model it was told to, and goes on with this one.
                if let Some(model) = string(&response["model"]).filter(|_| response["subtype"] == "error") {
                    out.event(Event::Model(model));
                }
            }
            "command_lifecycle" => self.taken_up(line, out),
            "tool_progress" => self.progress(Phase::Tool, string(&line["tool_name"]), out),
            "rate_limit_event" => {
                let limit = &line["rate_limit_info"];
                if let Some(turn) = self.turn.as_mut().filter(|_| limit["status"] == "rejected") {
                    turn.resets_at = limit["resetsAt"].as_i64().map(|at| at * 1000);
                }
            }
            _ => {}
        }
    }

    fn system(&mut self, line: &Value, out: &mut Out) {
        if let Some(mode) = string(&line["permissionMode"]) {
            self.running_mode = mode;
        }
        match words(&line["subtype"]) {
            "init" => self.starts(line, out),
            "status" => {
                let phase = if line["status"] == "compacting" { Phase::Compacting } else { Phase::Working };
                self.progress(phase, None, out);
            }
            "thinking_tokens" => self.progress(Phase::Thinking, None, out),
            "api_retry" => {
                let attempts = format!("{}/{}", line["attempt"], line["max_retries"]);
                self.progress(Phase::Retrying, Some(attempts), out);
            }
            "compact_boundary" => {
                let about = &line["compact_metadata"];
                let trigger = if about["trigger"] == "manual" { Trigger::Manual } else { Trigger::Auto };
                let (pre_tokens, post_tokens) = (about["pre_tokens"].as_u64(), about["post_tokens"].as_u64());
                let part = Part::Compaction { trigger, pre_tokens, post_tokens, summary: None, background: None };
                out.event(Event::part(part));
                if let Some(tokens) = post_tokens {
                    self.fills(tokens, out);
                }
            }
            "hook_response" => out.event(Event::Hook(hooks::ran(line))),
            "informational" if line["prevent_continuation"] == true => out.event(hooks::end(words(&line["content"]))),
            "commands_changed" => commands(&line["commands"], out),
            "background_tasks_changed" => self.runs_beside(&line["tasks"], out),
            "task_notification" => {
                let state = match words(&line["status"]) {
                    "completed" => BackgroundState::Completed,
                    "failed" => BackgroundState::Error,
                    _ => BackgroundState::Cancelled,
                };
                out.event(Event::Over { id: words(&line["task_id"]).into(), state });
            }
            "task_started" => {
                let (id, call) = (words(&line["task_id"]), string(&line["tool_use_id"]));
                if let Some(task) = self.background.iter_mut().find(|task| task.id == id && task.tool_id != call) {
                    task.tool_id = call;
                    out.event(Event::Background(self.background.clone()));
                }
            }
            _ => {}
        }
    }

    /// An answer begins: to a prompt, or to something it had left running.
    fn starts(&mut self, line: &Value, out: &mut Out) {
        let session = string(&line["session_id"]);
        if let Some(id) = session.clone().filter(|_| self.session != session) {
            self.session = session;
            out.event(Event::Session { id, resume_at: None });
        }
        self.model = string(&line["model"]).map(|model| model.trim_end_matches(LARGE).into());
        if self.turn.is_none() {
            self.turn = Some(Turn::default());
            out.event(Event::Begin { text: "Background work finished".into(), label: None });
        }
    }

    fn fills(&mut self, tokens: u64, out: &mut Out) {
        self.tokens = tokens;
        out.event(Event::Context { tokens, window: self.window, breakdown: None });
    }

    fn runs_beside(&mut self, tasks: &Value, out: &mut Out) {
        let tasks = list(tasks).filter(|task| task["ambient"] != true).map(|task| {
            let id = words(&task["task_id"]).to_string();
            let known = self.background.iter().find(|known| known.id == id);
            let kind = match words(&task["task_type"]) {
                "local_bash" => BackgroundKind::Shell,
                "local_agent" | "remote_agent" => BackgroundKind::Agent,
                "monitor" | "mcp_task" => BackgroundKind::Monitor,
                "local_workflow" => BackgroundKind::Workflow,
                _ => BackgroundKind::Other,
            };
            let tool_id = known.and_then(|known| known.tool_id.clone());
            Background { kind, description: words(&task["description"]).into(), tool_id, id }
        });
        self.background = tasks.collect();
        out.event(Event::Background(self.background.clone()));
    }

    fn piece(&mut self, event: &Value, out: &mut Out) {
        let (index, delta) = (event["index"].as_u64().unwrap_or_default(), &event["delta"]);
        match words(&event["type"]) {
            "message_start" => {
                let message = &event["message"];
                self.message = Message { id: words(&message["id"]).into(), calls: BTreeMap::new() };
                let model = string(&message["model"]);
                // It answers with another one when the one asked for is down, or refuses.
                if let Some(other) = model.clone().filter(|_| self.model.is_some() && self.model != model) {
                    self.model = model;
                    out.event(Event::Model(other));
                }
                let usage = &message["usage"];
                let fields = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"];
                self.fills(fields.iter().filter_map(|field| usage[field].as_u64()).sum(), out);
                caches(usage, out);
            }
            "content_block_start" if event["content_block"]["type"] == "tool_use" => {
                let block = &event["content_block"];
                let tool_id = words(&block["id"]).to_string();
                self.message.calls.insert(index, tool_id.clone());
                let (name, input) = (words(&block["name"]).into(), block["input"].clone());
                self.call(Tool { tool_id, name, input, input_text: Some(Some(String::new())), ..Tool::default() }, out);
            }
            "content_block_delta" => match words(&delta["type"]) {
                "text_delta" => out.event(Event::Text(words(&delta["text"]).into())),
                "thinking_delta" => out.event(Event::Thinking(words(&delta["thinking"]).into())),
                "input_json_delta" => {
                    if let Some(tool_id) = self.message.calls.get(&index).cloned() {
                        out.event(Event::Input { tool_id, text: words(&delta["partial_json"]).into() });
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn whole(&mut self, line: &Value, out: &mut Out) {
        let message = &line["message"];
        if let Some(error) = string(&line["error"]) {
            // Its text comes back with the result, which ends the turn.
            if let Some(turn) = &mut self.turn {
                turn.refused = Some(error);
            }
            return;
        }
        let streamed = message["id"] == self.message.id.as_str();
        for block in list(&message["content"]) {
            match words(&block["type"]) {
                // What `/cost` and its like answer, which no model wrote.
                "text" if !streamed => out.event(Event::Text(words(&block["text"]).into())),
                "tool_use" => {
                    let (name, input) = (words(&block["name"]).to_string(), block["input"].clone());
                    let documents = diffs(&name, &input);
                    self.call(
                        Tool { tool_id: words(&block["id"]).into(), name, input, documents, ..Tool::default() },
                        out,
                    );
                }
                _ => {}
            }
        }
    }

    fn call(&mut self, tool: Tool, out: &mut Out) {
        if let Some(turn) = &mut self.turn {
            turn.calls.insert(tool.tool_id.clone(), tool.clone());
            out.event(Event::Tool(Box::new(tool)));
        }
    }

    fn results(&mut self, line: &Value, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        for block in list(&line["message"]["content"]) {
            let Some(mut tool) = turn.calls.remove(words(&block["tool_use_id"])) else { continue };
            tool.status = if block["is_error"] == true { ToolStatus::Error } else { ToolStatus::Done };
            tool.output = Some(output(&block["content"], &mut tool.documents));
            out.event(Event::Tool(Box::new(tool)));
        }
    }

    fn taken_up(&mut self, line: &Value, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        let (id, state) = (words(&line["command_uuid"]), words(&line["state"]));
        if !matches!(state, "started" | "cancelled") || !turn.waiting.iter().any(|waiting| waiting == id) {
            return;
        }
        turn.waiting.retain(|waiting| waiting != id);
        turn.busy |= state == "started";
        // Stopped before it began: no result comes for that.
        if turn.waiting.is_empty() && !turn.busy {
            self.end(Outcome::Stopped, out);
        }
    }

    fn result(&mut self, line: &Value, out: &mut Out) {
        let mut models = line["modelUsage"].as_object().into_iter().flatten();
        let used = models.find(|(name, _)| self.model.as_deref() == Some(name.trim_end_matches(LARGE)));
        let window = used.and_then(|(_, used)| used["contextWindow"].as_u64());
        if window.is_some() && window != self.window {
            self.window = window;
            self.fills(self.tokens, out);
        }
        let Some(turn) = &mut self.turn else { return };
        add(&mut turn.usage, line);
        turn.busy = false;
        if !turn.waiting.is_empty() && line["startup_failure_reason"].is_null() {
            return;
        }
        if let Some((id, last)) = self.session.clone().zip(turn.last.take()) {
            out.event(Event::Session { id, resume_at: Some(last) });
        }
        let outcome = if turn.interrupted {
            Outcome::Stopped
        } else if line["is_error"] == true {
            failure::outcome(turn.refused.as_deref(), line, turn.resets_at)
        } else {
            Outcome::Done
        };
        self.end(outcome, out);
    }
}

/// What the answer took, with the calls the program makes on the side: a summary, a title, a check.
fn add(usage: &mut Usage, line: &Value) {
    let (used, names) = match line["model_usage_since_last_result"].as_object() {
        Some(models) => (
            models.values().collect(),
            ["inputTokens", "outputTokens", "cacheReadInputTokens", "cacheCreationInputTokens"],
        ),
        // An older version counts the answer alone, and gives no cost for it.
        None => (
            vec![&line["usage"]],
            ["input_tokens", "output_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"],
        ),
    };
    let mut written = 0;
    for used in used {
        let [input, output, read, write] = names.map(|name| used[name].as_u64().unwrap_or_default());
        usage.input_tokens += input;
        usage.output_tokens += output;
        usage.cache_read_tokens += read;
        usage.cache_write_tokens += write;
        written += write;
        if let Some(cost) = used["costUSD"].as_f64() {
            *usage.cost_usd_equivalent.get_or_insert_default() += cost;
        }
    }
    // It keeps for an hour all that it does not say it keeps for less.
    let short = line["usage"]["cache_creation"]["ephemeral_5m_input_tokens"].as_u64().unwrap_or_default();
    if written > short {
        *usage.cache_write_hour_tokens.get_or_insert_default() += written - short;
    }
}

/// What a request left in the cache. The end of a conversation, which the next one needs most, is kept the least.
fn caches(usage: &Value, out: &mut Out) {
    let wrote = |field: &str| usage["cache_creation"][field].as_u64().is_some_and(|tokens| tokens > 0);
    let kept = [("ephemeral_5m_input_tokens", 300), ("ephemeral_1h_input_tokens", 3600)];
    let kept = kept.into_iter().find(|(field, _)| wrote(field));
    let read = usage["cache_read_input_tokens"].as_u64().is_some_and(|tokens| tokens > 0);
    if kept.is_some() || read {
        out.event(Event::Cached(kept.map(|(_, seconds)| Cached { seconds, most: None, reported: true })));
    }
}

fn commands(list: &Value, out: &mut Out) {
    let Some(list) = list.as_array() else { return };
    let filled = |value: &Value| string(value).filter(|text| !text.is_empty());
    let commands = list.iter().filter_map(|command| {
        let name = string(&command["name"])?;
        Some(Command { name, description: filled(&command["description"]), hint: filled(&command["argumentHint"]) })
    });
    out.event(Event::Commands(commands.collect()));
}

/// What an edit changes, readable before it is done.
pub(super) fn diffs(name: &str, input: &Value) -> Vec<Document> {
    let path = words(&input["file_path"]);
    let diff = |old: &Value, new: &Value| Document::Diff {
        path: path.into(),
        old_text: words(old).into(),
        new_text: words(new).into(),
    };
    let edit = |edit: &Value| diff(&edit["old_string"], &edit["new_string"]);
    match name {
        "Edit" => vec![edit(input)],
        "Write" => vec![diff(&Value::Null, &input["content"])],
        "MultiEdit" => list(&input["edits"]).map(edit).collect(),
        _ => vec![],
    }
}

/// The text of a result. Its images go to `documents`.
pub(super) fn output(content: &Value, documents: &mut Vec<Document>) -> String {
    let Some(blocks) = content.as_array() else { return words(content).into() };
    let mut said = vec![];
    for block in blocks {
        let source = &block["source"];
        match words(&block["type"]) {
            "text" => said.push(words(&block["text"]).to_string()),
            "image" if source["type"] == "base64" => {
                let (mime_type, data) = (words(&source["media_type"]).into(), words(&source["data"]).into());
                documents.push(Document::Image { mime_type, data, alt: None });
            }
            _ => said.push(block.to_string()),
        }
    }
    said.join("\n")
}
