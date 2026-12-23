//! What dsh tells while a turn runs. The module of Boite leaves out what nobody draws.

use super::{Dsh, State, WINDOW};
use crate::{
    Event, Out,
    read::{list, string, text, words},
};
use api::{
    hooks::{Outcome, Ran},
    messages::{Part, Tool, ToolStatus, Trigger},
    threads::{Breakdown, Phase},
    turns::Usage,
};
use serde_json::{Value, json};

/// How much of what a call says of itself is shown, in letters.
const SUMMARY: usize = 180;

impl Dsh {
    pub(super) fn notice(&mut self, method: &str, told: &Value, out: &mut Out) {
        if !matches!(self.state, State::Starting | State::Running | State::Compacting)
            || self.id.as_deref() != told["sessionId"].as_str()
        {
            return;
        }
        self.is_heard = true;
        match (method, words(&told["type"])) {
            ("user-question.cancelled", _) => self.withdraw(&told["requestId"], out),
            ("boite.delta", "text-delta") => out.event(Event::Text(text(&told["text"]))),
            ("boite.delta", "reasoning-delta") => out.event(Event::Thinking(text(&told["text"]))),
            ("boite.compacted", _) => self.shortened(told, out),
            ("session.event", _) => self.happened(words(&told["event"]["type"]), &told["event"]["data"], out),
            _ => {}
        }
    }

    fn shortened(&mut self, told: &Value, out: &mut Out) {
        self.turn.is_shorter = true;
        let tokens = |name: &str| told[name].as_u64().filter(|tokens| *tokens > 0);
        let is_asked = self.state == State::Compacting;
        out.event(Event::part(Part::Compaction {
            trigger: if is_asked { Trigger::Manual } else { Trigger::Auto },
            pre_tokens: tokens("before"),
            post_tokens: tokens("after"),
            summary: None,
            background: (told["background"] == true).then_some(true),
        }));
        if let Some(tokens) = tokens("after") {
            out.event(Event::Context { tokens, window: Some(WINDOW), breakdown: None });
        }
    }

    fn happened(&mut self, kind: &str, data: &Value, out: &mut Out) {
        match kind {
            "assistant/message" => {
                let used = self.uses(&data["usage"], out).filter(|used| used.tokens() > 0);
                if let Some(used) = used {
                    let breakdown = Some(Breakdown {
                        input: used.input_tokens,
                        cache: used.cache_read_tokens + used.cache_write_tokens,
                        output: used.output_tokens,
                    });
                    out.event(Event::Context { tokens: used.tokens(), window: Some(WINDOW), breakdown });
                }
            }
            "compaction/summary" => drop(self.uses(&data["usage"], out)),
            "compaction/start" => out.event(Event::phase(Phase::Compacting)),
            "tool/call" => self.calls(data, out),
            "tool/result" => self.called(&data["message"], out),
            "hook/result" => out.event(Event::Hook(ran(data))),
            "turn/end" => {
                let reason = &data["reason"];
                self.turn.is_complete = reason["kind"] == "completed";
                if !self.turn.is_complete && !self.turn.is_stopped {
                    let said = string(&reason["error"]["message"]).filter(|said| !said.is_empty());
                    self.turn.error = Some(said.unwrap_or_else(|| format!("dsh: {}", words(&reason["kind"]))));
                }
            }
            _ => {}
        }
    }

    /// dsh counts each request, and a turn is all of them. Gives what this one has in the window.
    fn uses(&mut self, used: &Value, out: &mut Out) -> Option<Usage> {
        used.as_object().filter(|used| !used.is_empty())?;
        let count = |name: &str| used[name].as_u64().unwrap_or_default();
        let used = Usage {
            input_tokens: count("inputTokens"),
            output_tokens: count("outputTokens"),
            cache_read_tokens: count("cacheReadTokens"),
            cache_write_tokens: count("cacheWriteTokens"),
            ..Usage::default()
        };
        self.turn.used = self.turn.used + used;
        out.event(Event::Usage(self.turn.used));
        Some(used)
    }

    fn calls(&mut self, told: &Value, out: &mut Out) {
        let (tool_id, name) = (text(&told["callId"]), text(&told["name"]));
        // They come as the model wrote them, which is not always JSON.
        let parsed = told["arguments"].as_str().and_then(|written| serde_json::from_str(written).ok());
        let input: Value = parsed.unwrap_or_else(|| told["arguments"].clone());
        let summary = ["description", "command", "path", "file_path"].into_iter().map(|name| words(&input[name]));
        let summary = summary.filter(|_| self.session.sums_up).find(|said| !said.is_empty());
        let summary = summary.map(|said| said.chars().take(SUMMARY).collect());
        let call = Tool { tool_id: tool_id.clone(), name, input, summary, ..Tool::default() };
        self.turn.calls.insert(tool_id, call.clone());
        out.event(Event::tool(call));
    }

    fn called(&mut self, told: &Value, out: &mut Out) {
        let Some(call) = self.turn.calls.remove(words(&told["toolCallId"])) else { return };
        let texts = list(&told["content"]).map(|block| words(&block["text"])).filter(|text| !text.is_empty());
        let output = texts.collect::<Vec<_>>().join("\n");
        let status = if told["isError"] == true { ToolStatus::Error } else { ToolStatus::Done };
        out.event(Event::tool(Tool { status, output: (!output.is_empty()).then_some(output), ..call }));
    }
}

/// What came of a hook of the person.
fn ran(told: &Value) -> Ran {
    let outcome = match words(&told["decision"]) {
        "block" | "deny" => Outcome::Blocked,
        "stop" => Outcome::Stopped,
        _ if told["exitCode"] == json!(0) => Outcome::Ok,
        _ => Outcome::Failed,
    };
    Ran {
        event: text(&told["point"]),
        name: text(&told["handlerId"]),
        outcome,
        message: string(&told["stderrSummary"]).filter(|said| !said.is_empty()),
    }
}
