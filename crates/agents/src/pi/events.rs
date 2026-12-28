//! What pi tells by itself, and what that makes of the turn.

use super::{Asked, Pi, State, asks::is_past, protected::READY};
use crate::{
    Background, Cached, Event, Out, cache,
    read::{list, string, text, words},
};
use api::{
    logs::Level,
    messages::{Part, Tool, ToolStatus, Trigger},
    threads::{BackgroundKind, BackgroundState, Phase},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A call that runs. Its end does not say again what it was asked.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Call {
    name: String,
    input: Value,
}

impl Call {
    /// What it is about, when it was asked to go on beside the answer.
    pub(super) fn beside(&self) -> Option<String> {
        let is_asked = ["run_in_background", "background"].iter().any(|asked| self.input[asked] == true);
        let told = ["description", "command", "prompt", "task", "objective"];
        let told = told.iter().map(|told| words(&self.input[told])).find(|told| !told.trim().is_empty());
        is_asked.then(|| told.unwrap_or(&self.name).into())
    }
}

/// What the extension of Boite says of the level: the one the arguments name, and the one that came with another model.
const LAUNCHED: &str = "boite:launch-thinking-level";
const LEVEL: &str = "boite:model-thinking-level";
/// What pi says of an agent beside the conversation that is done.
const REPORT: &str = "subagent-notification";

/// How long the provider keeps what a request left in its prompt cache, when it says so or publishes it.
fn kept(answer: &Value) -> Option<Cached> {
    let used = &answer["usage"];
    match (answer["api"].as_str()?, answer["provider"].as_str()?) {
        ("anthropic-messages", "anthropic") => {
            used["cacheWrite"].as_u64().filter(|written| *written > 0)?;
            let reported = |hour| Cached { seconds: if hour > 0 { 3600 } else { 300 }, most: None, reported: true };
            // An older pi does not tell the two apart.
            Some(used["cacheWrite1h"].as_u64().map_or(cache::ANTHROPIC, reported))
        }
        ("openai-responses" | "openai-codex-responses", "openai" | "openai-codex") => {
            cache::openai(answer["model"].as_str()?)
        }
        _ => None,
    }
}

impl Pi {
    pub(super) fn event(&mut self, told: &Value, out: &mut Out) {
        self.beside(told, out);
        if is_past(told) {
            self.expire(out);
        }
        match words(&told["type"]) {
            "extension_ui_request" => self.dialog(told, out),
            "agent_settled" => self.settle(out),
            // An extension can change it too.
            "thinking_level_changed" => self.thinks(string(&told["level"])),
            "extension_error" => {
                let (path, error) = (words(&told["extensionPath"]), words(&told["error"]));
                out.event(Event::Log(Level::Warn, format!("pi extension {path}: {error}")));
            }
            _ if !self.is_busy() => {}
            "message_update" => {
                let piece = &told["assistantMessageEvent"];
                match words(&piece["type"]) {
                    "text_delta" => out.event(Event::Text(text(&piece["delta"]))),
                    "thinking_delta" => out.event(Event::Thinking(text(&piece["delta"]))),
                    _ => {}
                }
            }
            "tool_execution_start" => self.calls(told, out),
            "tool_execution_end" => self.called(told, out),
            "message_start" if told["message"]["role"] == "user" => self.reads(&told["message"]["content"], out),
            "message_end" if told["message"]["role"] == "assistant" => self.answered(&told["message"], out),
            "auto_retry_start" => {
                let count = |value: &Value| value.as_u64().map_or("?".into(), |count| count.to_string());
                let detail = format!("{}/{}", count(&told["attempt"]), count(&told["maxAttempts"]));
                out.event(Event::Progress { phase: Phase::Retrying, detail: Some(detail) });
            }
            "auto_retry_end" => {
                out.event(Event::phase(Phase::Working));
                if told["success"] == false {
                    let why = string(&told["finalError"]).filter(|why| !why.is_empty()).or(self.turn.error.take());
                    self.turn.error = why.or(Some("pi gave up retrying the request".into()));
                }
            }
            "compaction_start" => out.event(Event::phase(Phase::Compacting)),
            // The one that was asked for is told in the answer to that.
            "compaction_end" if told["reason"] != "manual" && told["aborted"] != true && told["result"].is_object() => {
                self.uses(&told["result"]["usage"], out);
                self.summed(&told["result"], true, out);
            }
            "compaction_end" if told["reason"] != "manual" && told["aborted"] != true => {
                let why = string(&told["errorMessage"]).filter(|why| !why.is_empty());
                let why = why.unwrap_or_else(|| "no reason given".into());
                out.event(Event::Log(Level::Warn, format!("pi: the automatic compaction failed: {why}")));
            }
            // The one that Boite made beside the work comes as any entry of an extension.
            "entry_appended" if told["entry"]["type"] == "compaction" && is_beside(&told["entry"]) => {
                self.uses(&told["entry"]["usage"], out);
                self.summed(&told["entry"], true, out);
            }
            _ => {}
        }
    }

    /// pi reads the prompt first, then what was added, one at a time and in its order. It may have made other words of
    /// one, which is the oldest then.
    fn reads(&mut self, content: &Value, out: &mut Out) {
        if !std::mem::replace(&mut self.turn.is_read, true) {
            return;
        }
        let said = content.as_str().or_else(|| content[0]["text"].as_str()).unwrap_or_default();
        let at = self.turn.added.iter().position(|(_, words)| words == said).unwrap_or(0);
        self.turn.added.remove(at).into_iter().for_each(|(mark, _)| out.event(Event::Taken(mark)));
    }

    fn is_busy(&self) -> bool {
        matches!(self.state, State::Starting | State::Running | State::Compacting)
    }

    fn calls(&mut self, told: &Value, out: &mut Out) {
        let (id, name, input) = (text(&told["toolCallId"]), text(&told["toolName"]), told["args"].clone());
        if !id.is_empty() {
            self.turn.calls.insert(id.clone(), Call { name: name.clone(), input: input.clone() });
            out.event(Event::tool(Tool { tool_id: id, name, input, ..Tool::default() }));
        }
    }

    fn called(&mut self, told: &Value, out: &mut Out) {
        let id = text(&told["toolCallId"]);
        if id.is_empty() {
            return;
        }
        let known = self.turn.calls.remove(&id);
        let (name, input) = known.map_or((text(&told["toolName"]), Value::Null), |call| (call.name, call.input));
        let status = if told["isError"] == true { ToolStatus::Error } else { ToolStatus::Done };
        out.event(Event::tool(Tool {
            tool_id: id,
            name,
            input,
            output: shown(&told["result"]),
            status,
            ..Tool::default()
        }));
    }

    fn answered(&mut self, message: &Value, out: &mut Out) {
        let used = &message["usage"];
        self.uses(used, out);
        let cut = ["error", "aborted"].iter().any(|reason| message["stopReason"] == *reason);
        let counts = ["input", "output", "cacheRead", "cacheWrite"].map(|name| used[name].as_u64().unwrap_or_default());
        let tokens = counts.iter().sum();
        if self.turn.is_shorter && !cut && tokens > 0 {
            self.turn.is_shorter = false;
            out.event(Event::Context { tokens, window: self.model["contextWindow"].as_u64(), breakdown: None });
        }
        let kept = kept(message);
        if kept.is_some() || counts[2] > 0 {
            out.event(Event::Cached(kept));
        }
        // pi may ask again by itself, so this is not the end yet.
        self.turn.error = (message["stopReason"] == "error")
            .then(|| string(&message["errorMessage"]).unwrap_or("the pi agent failed the turn".into()));
    }

    /// pi counts each request, and a turn is all of them.
    pub(super) fn uses(&mut self, used: &Value, out: &mut Out) {
        if !used.is_object() {
            return;
        }
        let count = |name: &str| used[name].as_u64().unwrap_or_default();
        let (written, hour) = (count("cacheWrite"), count("cacheWrite1h"));
        let used = Usage {
            input_tokens: count("input"),
            output_tokens: count("output"),
            cache_read_tokens: count("cacheRead"),
            cache_write_tokens: written,
            cache_write_hour_tokens: Some(hour.min(written)).filter(|hour| *hour > 0),
            cost_usd_equivalent: used["cost"]["total"].as_f64(),
            buckets: None,
        };
        self.turn.used = self.turn.used + used;
        out.event(Event::Usage(self.turn.used));
    }

    /// The conversation is shorter. How much is left is only known once a request has it.
    pub(super) fn summed(&mut self, told: &Value, is_auto: bool, out: &mut Out) {
        self.turn.is_shorter = true;
        out.event(Event::part(Part::Compaction {
            trigger: if is_auto { Trigger::Auto } else { Trigger::Manual },
            pre_tokens: told["tokensBefore"].as_u64(),
            post_tokens: told["estimatedTokensAfter"].as_u64(),
            summary: None,
            background: is_beside(told).then_some(true),
        }));
    }

    fn ended_beside(&mut self, agent: &str, how: &str, out: &mut Out) {
        if self.beside.remove(agent).is_some() {
            let state = match how {
                "error" => BackgroundState::Error,
                "stopped" | "aborted" => BackgroundState::Cancelled,
                _ => BackgroundState::Completed,
            };
            out.event(Event::Over { id: agent.into(), state });
        }
    }

    /// An agent of an extension works on after the call that started it. pi has no word for that but what the call says.
    fn beside(&mut self, told: &Value, out: &mut Out) {
        let count = self.beside.len();
        let message = &told["message"];
        let is_report = told["type"] == "message_start" && message["customType"] == REPORT;
        if told["type"] == "tool_execution_end" && told["isError"] != true {
            let details = &told["result"]["details"];
            let agent = text(&details["agentId"]);
            match words(&details["status"]) {
                _ if agent.is_empty() => {}
                "background" => {
                    let input = self.turn.calls.get(words(&told["toolCallId"])).map(|call| &call.input);
                    let told = [&details["description"], input.map_or(&Value::Null, |input| &input["description"])];
                    let told = told.into_iter().map(words).find(|told| !told.is_empty());
                    self.beside.insert(agent.clone(), told.map_or(agent, String::from));
                }
                how @ ("completed" | "error" | "stopped" | "aborted") => self.ended_beside(&agent, how, out),
                _ => {}
            }
        } else if is_report {
            let details = &message["details"];
            for agent in [details].into_iter().chain(list(&details["others"])) {
                self.ended_beside(words(&agent["id"]), words(&agent["status"]), out);
            }
        }
        if self.beside.len() != count {
            let agent = |(id, description): (&String, &String)| Background {
                id: id.clone(),
                kind: BackgroundKind::Agent,
                description: description.clone(),
                tool_id: None,
            };
            out.event(Event::Background(self.beside.iter().map(agent).collect()));
        }
        // It answers that by itself, unless it only keeps it for the next prompt.
        if is_report && self.state == State::Ready {
            self.state = State::Running;
            out.event(Event::Begin { text: "Background work finished".into(), label: None, is_wake: false });
            self.order("get_state", json!({}), Asked::Idle, out);
        }
    }

    /// What an extension of Boite says to it, and to nobody else.
    pub(super) fn status(&mut self, told: &Value) {
        let says = words(&told["statusText"]);
        match words(&told["statusKey"]) {
            LAUNCHED if self.state == State::Opening => return self.launched = Some(says.into()),
            READY => return self.is_held = true,
            LEVEL => {}
            _ => return,
        }
        let Ok(told) = serde_json::from_str::<Value>(says) else { return };
        let Some(level) = string(&told["level"]) else { return };
        if self.model["provider"] != told["provider"] || self.model["id"] != told["id"] {
            // An extension of the person picked it. What it sees is read before the next prompt with an image.
            self.model = json!({ "provider": told["provider"], "id": told["id"], "input": ["text"] });
        }
        for name in ["reasoning", "thinkingLevelMap"] {
            self.model[name] = told[name].clone();
        }
        (self.level, self.own) = (Some(level.clone()), Some(level));
    }
}

/// Whether the summary was made while the agent worked on, by the extension of Boite.
fn is_beside(told: &Value) -> bool {
    told["details"]["boiteBackground"] == true
}

/// What a call came to: the texts of it, and a word for each thing that is none.
fn shown(result: &Value) -> Option<String> {
    let Some(blocks) = result["content"].as_array() else {
        return string(result).or_else(|| (!result.is_null()).then(|| result.to_string()));
    };
    let block = |block: &Value| match words(&block["type"]) {
        "text" => text(&block["text"]),
        "" => "[content]".into(),
        kind => format!("[{kind}]"),
    };
    (!blocks.is_empty()).then(|| blocks.iter().map(block).collect::<Vec<_>>().join("\n"))
}
