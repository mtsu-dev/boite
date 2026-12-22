//! What Muse does in a turn, as the parts of a message: text, reasoning, cards, tasks, summaries.

use super::{Muse, State, text};
use crate::{Event, Failure, Out, Outcome, PartEvent};
use api::{
    messages::{Part, Tool, ToolStatus, Trigger},
    threads::{Phase, Task, TaskStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the pieces of an item are of.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Kind {
    Answer,
    Reasoning,
    Call,
}

impl Muse {
    pub(super) fn item(&mut self, method: &str, params: &Value, out: &mut Out) {
        let item = &params["item"];
        match method {
            "item/delta" => self.piece(params, out),
            "item/started" | "item/updated" | "item/completed" => match item["kind"].as_str() {
                Some("agentMessage") => self.whole(Kind::Answer, item, "text", &item["text"], out),
                Some("reasoning") => {
                    self.whole(Kind::Reasoning, item, "text", &item["text"], out);
                    for (index, summary) in item["summary"].as_array().into_iter().flatten().enumerate() {
                        self.whole(Kind::Reasoning, item, &format!("summary.{index}"), summary, out);
                    }
                }
                // Muse has read it.
                Some("userMessage") => self.turn.added.retain(|added| item["commandId"] != *added.order),
                _ => self.call(item, method == "item/started", out),
            },
            _ => {}
        }
    }

    /// More of an item. It does not say of which turn: one that this turn does not know is of another.
    fn piece(&mut self, params: &Value, out: &mut Out) {
        let (id, field, delta) = (text(&params["itemId"]), text(&params["field"]), text(&params["delta"]));
        match self.turn.items.get(&id) {
            Some(Kind::Call) if field == "output" => out.event(Event::Output { tool_id: id, text: delta }),
            Some(kind @ (Kind::Answer | Kind::Reasoning)) => {
                let name = format!("{id} {field}");
                self.turn.drawn.piece(&name, &delta);
                self.write(*kind == Kind::Reasoning, name, delta, out);
            }
            Some(Kind::Call) | None => {}
        }
    }

    /// The whole of a text, of which the pieces showed all or a part.
    fn whole(&mut self, kind: Kind, item: &Value, field: &str, whole: &Value, out: &mut Out) {
        let id = text(&item["itemId"]);
        let name = format!("{id} {field}");
        if self.turn.items.insert(id, kind).is_none() {
            let phase = if kind == Kind::Reasoning { Phase::Thinking } else { Phase::Working };
            out.event(Event::Progress { phase, detail: None });
        }
        let rest = self.turn.drawn.rest(&name, whole.as_str().unwrap_or_default());
        if !rest.is_empty() {
            self.write(kind == Kind::Reasoning, name, rest.into(), out);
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

    /// While a call runs, its output comes in pieces, and what else changes of it is not shown.
    fn call(&mut self, item: &Value, is_new: bool, out: &mut Out) {
        let Some(tool) = card(item) else { return };
        let runs = tool.status == ToolStatus::Running;
        if runs && !is_new {
            return;
        }
        self.turn.items.insert(tool.tool_id.clone(), Kind::Call);
        self.turn.writing = None;
        out.event(Event::Tool(Box::new(tool)));
        out.event(Event::Progress { phase: if runs { Phase::Tool } else { Phase::Waiting }, detail: None });
    }

    /// A summary of the conversation. One that the person asked for is told under the name of the last turn.
    pub(super) fn compaction(&mut self, item: &Value, out: &mut Out) {
        let is_ours = match &self.state {
            State::Compacting => true,
            State::Running(turn) => item["turnId"] == **turn,
            State::Opening | State::Shut | State::Ready | State::Starting => false,
        };
        let id = text(&item["itemId"]);
        if !is_ours || id == self.summary {
            return;
        }
        if item["status"] == "inProgress" {
            return out.event(Event::Progress { phase: Phase::Compacting, detail: None });
        }
        self.summary = id;
        self.turn.writing = None;
        let (pre_tokens, post_tokens) = (item["tokensBefore"].as_u64(), item["tokensAfter"].as_u64());
        if let Some(tokens) = post_tokens {
            out.event(Event::Context { tokens, window: self.window });
        }
        let (outcome, shown) = match item["outcome"].as_str() {
            Some("noop") => (Outcome::Done, Some(nothing(&item["reason"]))),
            Some("failed" | "cancelled") => {
                let why = item["reason"].as_str().or(item["failureReason"].as_str());
                let message = why.unwrap_or("Muse could not compact the context").into();
                (Outcome::Failed { why: Failure::Other, message }, None)
            }
            _ => {
                let trigger = if item["trigger"] == "auto" { Trigger::Auto } else { Trigger::Manual };
                (Outcome::Done, Some(Part::Compaction { trigger, pre_tokens, post_tokens, summary: None }))
            }
        };
        if self.state == State::Compacting {
            self.compacted(outcome, shown, out);
        } else {
            out.events.extend(shown.map(|part| Event::Part(Box::new(PartEvent(part)))));
        }
    }
}

/// What is shown for a summary that had nothing to say.
pub(super) fn nothing(reason: &Value) -> Part {
    let reason = reason.as_str().map_or(String::new(), |reason| format!(" ({reason})"));
    let notice = json!({ "kind": "nothing_to_compact" });
    Part::Notice { notice, detail: format!("Muse had nothing to compact{reason}") }
}

/// The card of a call, under the names the app draws.
fn card(item: &Value) -> Option<Tool> {
    let status = match item["status"].as_str() {
        Some("completed") => ToolStatus::Done,
        Some("rejected") => ToolStatus::Denied,
        Some("failed" | "cancelled" | "timedOut") => ToolStatus::Error,
        _ => ToolStatus::Running,
    };
    let said = |value: &Value| value.as_str().map(String::from);
    let mut tool = Tool { tool_id: text(&item["itemId"]), status, ..Tool::default() };
    match item["kind"].as_str()? {
        // Its questions have cards of their own.
        "toolCall" if item["tool"] == "request_user_input" => return None,
        "toolCall" => {
            // The model wrote them, and may have written anything.
            let args = text(&item["args"]);
            tool.input = serde_json::from_str(&args).unwrap_or_else(|_| json!({ "args": args }));
            tool.name = item["tool"].as_str().unwrap_or("tool").into();
            tool.output = said(&item["visibleOutput"]);
            if tool.name == "bash" {
                tool.name = "Bash".into();
                ran(&mut tool);
            }
        }
        "subagent" => {
            tool.name = "Task".into();
            tool.input = json!({ "objective": item["objective"], "role": item["role"] });
            tool.output = said(&item["result"]["summary"]).or(said(&item["result"]["text"]));
        }
        _ => return None,
    }
    if tool.output.is_none() && status != ToolStatus::Running {
        tool.output = said(&item["failureReason"]);
    }
    Some(tool)
}

/// Muse tells how a command ended in JSON, for its model to read.
fn ran(tool: &mut Tool) {
    let told = tool.output.as_deref().and_then(|output| serde_json::from_str::<Value>(output).ok());
    if let Some(told) = told.filter(|told| told["output"].is_string() && told["terminal_status"].is_string()) {
        tool.output = Some(text(&told["output"]));
        tool.exit_code = told["exit_code"].as_i64().and_then(|code| code.try_into().ok());
    }
}

pub(super) fn tasks(items: &Value) -> Vec<Task> {
    let kept = items.as_array().into_iter().flatten().enumerate().filter(|(_, item)| item["status"] != "cancelled");
    let task = |(index, item): (usize, &Value)| Task {
        id: index.to_string(),
        text: text(&item["text"]),
        status: match item["status"].as_str() {
            Some("completed") => TaskStatus::Completed,
            Some("inProgress") => TaskStatus::InProgress,
            _ => TaskStatus::Pending,
        },
    };
    kept.map(task).collect()
}
