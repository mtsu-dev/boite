//! What Claude Code writes, turned into events: all of it but the [answer](super::message).

use super::{
    Claude, failure, hooks, models, notices,
    size::{is_off, is_off_in_all},
};
use crate::{
    Background, Cached, Event, Failure, MOST, Out, Outcome,
    read::{list, string, words},
};
use api::{
    messages::{Part, Trigger},
    threads::{BackgroundKind, BackgroundState, Command, Phase},
    turns::Usage,
};
use serde_json::Value;
use std::mem::take;

/// How a model's name ends when it has its larger window. The API's name for it does not.
const LARGE: &str = "[1m]";

impl Claude {
    pub(super) fn read(&mut self, line: &Value, out: &mut Out) {
        self.schedules(line, out);
        let counts = [&line["message"]["usage"], &line["event"]["message"]["usage"], &line["event"]["usage"]];
        if let Some(turn) = self.turn.as_mut().filter(|_| counts.into_iter().any(is_off)) {
            turn.is_off = true;
        }
        // What a subagent says is no part of the answer.
        if line["parent_tool_use_id"].is_string() {
            return;
        }
        out.events.extend(notices::logged(line, self.session.is_none()));
        let kind = words(&line["type"]);
        if let Some(turn) = self.turn.as_mut().filter(|_| kind == "user" || line["subtype"] == "compact_boundary") {
            turn.keeps(line);
        }
        match kind {
            "system" => self.system(line, out),
            "stream_event" => self.piece(&line["event"], out),
            "assistant" => self.whole(line, out),
            "user" => self.results(line, out),
            "result" => {
                if self.turn.is_none() && !self.awaited.is_empty() {
                    self.last_word = Some(line.clone());
                }
                self.result(line, out);
            }
            "control_request" => self.asked(line, out),
            "control_cancel_request" => self.withdrawn(words(&line["request_id"]), out),
            "control_response" => {
                let response = &line["response"];
                self.confirms(response, out);
                self.room_confirmed(response);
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
            "prompt_suggestion" => {
                let guess = words(&line["suggestion"]).trim();
                if self.turn.is_none() && !guess.is_empty() {
                    out.event(Event::Suggestion(guess.into()));
                }
            }
            "tool_use_summary" => {
                let (text, calls) = (words(&line["summary"]).trim(), list(&line["preceding_tool_use_ids"]));
                if self.turn.is_some() && !text.is_empty() {
                    out.event(Event::Label { tool_ids: calls.filter_map(string).collect(), text: text.into() });
                }
            }
            "tool_progress" => {
                let is_retry = !matches!(line["subagent_retry"], Value::Null | Value::Bool(false));
                let phase = if is_retry { Phase::Retrying } else { Phase::Tool };
                self.progress(phase, string(&line["tool_name"]), out);
            }
            "rate_limit_event" => {
                if let Some(turn) = &mut self.turn {
                    turn.limits.note(&line["rate_limit_info"]);
                }
            }
            // The conversation was cleared: nothing fills the window.
            "conversation_reset" => {
                self.starts_anew(None);
                self.fills(0, out);
            }
            _ => {}
        }
    }

    fn system(&mut self, line: &Value, out: &mut Out) {
        if let Some(mode) = string(&line["permissionMode"]) {
            self.running_mode = mode;
        }
        if let Some(notice) = notices::read(line) {
            out.event(Event::part(notice));
        }
        match words(&line["subtype"]) {
            "init" => self.starts(line, out),
            "status" => {
                let phase = match words(&line["status"]) {
                    "compacting" => Phase::Compacting,
                    "requesting" => Phase::Waiting,
                    _ => Phase::Working,
                };
                self.progress(phase, None, out);
            }
            "thinking_tokens" => self.progress(Phase::Thinking, None, out),
            "task_progress" => {
                let detail = ["summary", "last_tool_name", "description"].iter().find_map(|field| string(&line[field]));
                self.progress(Phase::Tool, detail, out);
            }
            "model_refusal_fallback" | "model_refusal_no_fallback" => {
                self.is_elsewhere |= notices::fell_back(line).is_some();
                let is_ours = self.is_elsewhere || line["subtype"] == "model_refusal_no_fallback";
                let declined = self.turn.as_mut().filter(|_| is_ours).map(|turn| take(&mut turn.declined));
                if line["subtype"] == "model_refusal_fallback" {
                    declined.into_iter().flatten().rev().for_each(|id| out.event(Event::TakeBack(id)));
                }
            }
            "api_retry" => {
                self.again(out);
                let attempts = format!("{}/{}", line["attempt"], line["max_retries"]);
                self.progress(Phase::Retrying, Some(attempts), out);
            }
            "compact_boundary" => {
                let about = &line["compact_metadata"];
                let trigger = if about["trigger"] == "manual" { Trigger::Manual } else { Trigger::Auto };
                let (pre_tokens, post_tokens) = (about["pre_tokens"].as_u64(), about["post_tokens"].as_u64());
                let part = Part::Compaction { trigger, pre_tokens, post_tokens, summary: None, background: None };
                out.event(Event::part(part));
                self.starts_anew(post_tokens);
                if let Some(tokens) = post_tokens {
                    self.fills(tokens, out);
                }
            }
            "hook_response" => out.event(Event::Hook(hooks::ran(line))),
            // One that ends the turn for a copy has nothing to say to its person.
            "informational" if line["prevent_continuation"] == true && !self.swaps() => {
                out.event(hooks::end(words(&line["content"])));
            }
            "commands_changed" => commands(&line["commands"], out),
            "background_tasks_changed" => self.runs_beside(&line["tasks"], out),
            "task_notification" => {
                let id = words(&line["task_id"]);
                self.task_tools.remove(id);
                let state = match words(&line["status"]) {
                    "completed" => BackgroundState::Completed,
                    "failed" => BackgroundState::Error,
                    _ => BackgroundState::Cancelled,
                };
                out.event(Event::Over { id: id.into(), state });
            }
            "task_started" => {
                let (id, call) = (words(&line["task_id"]), string(&line["tool_use_id"]));
                if let Some(call) = call.as_ref().filter(|_| !id.is_empty()) {
                    self.task_tools.insert(id.into(), call.clone());
                }
                if let Some(task) = self.background.iter_mut().find(|task| task.id == id && task.tool_id != call) {
                    task.tool_id = call;
                    out.event(Event::Background(self.background.clone()));
                }
                self.room_listed(line, out);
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
            self.begins("Background work finished", false, out);
        }
    }

    /// A turn that nobody asked for.
    fn begins(&mut self, why: &str, is_wake: bool, out: &mut Out) {
        self.turn.get_or_insert_default();
        out.event(Event::Begin { text: why.into(), label: Some(why.into()), is_wake });
    }

    pub(super) fn fills(&mut self, tokens: u64, out: &mut Out) {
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
            let tool_id = known.and_then(|known| known.tool_id.clone()).or_else(|| self.task_tools.get(&id).cloned());
            Background { kind, description: words(&task["description"]).into(), tool_id, id }
        });
        self.background = tasks.collect();
        self.task_tools.retain(|id, tool| {
            self.background.iter().any(|task| task.id == *id)
                || self.turn.as_ref().is_some_and(|turn| turn.calls.contains_key(tool))
        });
        out.event(Event::Background(self.background.clone()));
    }

    fn taken_up(&mut self, line: &Value, out: &mut Out) {
        let (id, state) = (words(&line["command_uuid"]), words(&line["state"]));
        // It had asked to be woken, and its own timer was first. It may do so in the middle of another turn.
        if state == "started" && line["wakeup_source"] == "loop_wakeup" {
            self.begins("Scheduled wake", true, out);
        }
        let Some(turn) = &mut self.turn else { return };
        if !matches!(state, "started" | "cancelled") || !turn.waiting.iter().any(|waiting| waiting == id) {
            return;
        }
        turn.waiting.retain(|waiting| waiting != id);
        turn.steers.retain(|waiting| waiting != id);
        let added = turn.added.remove(id);
        if turn.swaps && !turn.interrupted && state == "cancelled" {
            // It is told to the one that goes on.
            added.iter().copied().for_each(|message| out.event(Event::Untold(message)));
        }
        turn.busy |= state == "started";
        if state == "started" {
            added.into_iter().for_each(|message| out.event(Event::Taken(message)));
        }
        // Stopped before it began: no result comes for that.
        if turn.waiting.is_empty() && !turn.busy {
            self.end(Outcome::Stopped, out);
        } else {
            self.ask_room(out);
        }
    }

    pub(super) fn result(&mut self, line: &Value, out: &mut Out) {
        let window = self.window_in(&line["modelUsage"]);
        if window.is_some() && window != self.window {
            self.window = window;
            self.fills(self.tokens, out);
        }
        if line["modelUsage"].is_object() {
            self.told = line["modelUsage"].clone();
        }
        let Some(turn) = &mut self.turn else { return };
        turn.is_off |= is_off_in_all(&line["model_usage_since_last_result"]);
        if turn.is_off {
            // It is written without a count, and what comes after it would pass for the whole.
            self.told = Value::Null;
        }
        add(&mut turn.usage, line);
        turn.busy = false;
        // It could not go back to where the conversation was cut, and must not go on with what was taken out of it.
        let is_lost = self.is_cut && line["subtype"] == "error_during_execution";
        let swaps = turn.swaps && !turn.interrupted;
        if swaps {
            take(&mut turn.added).into_values().for_each(|message| out.event(Event::Untold(message)));
        } else if !turn.waiting.is_empty() && !is_lost && line["startup_failure_reason"].is_null() {
            // The turn goes on with what waits, and ends as that does.
            let refused = turn.refused.take();
            if !turn.interrupted && fails(refused.as_ref(), line) {
                let model = self.asked.as_deref().unwrap_or_default();
                let outcome = failure::outcome(refused.as_ref(), line, &turn.limits, model);
                if let Outcome::Failed { message, .. } = outcome {
                    out.event(Event::part(Part::Error { message }));
                }
            }
            // What waits was asked for after what was stopped.
            turn.interrupted = false;
            return;
        }
        if let Some((id, last)) = self.session.clone().zip(turn.last.take()) {
            out.event(Event::Session { id, resume_at: Some(last) });
        }
        let outcome = if turn.interrupted || swaps {
            Outcome::Stopped
        } else if is_lost {
            let said = list(&line["errors"]).filter_map(Value::as_str).collect::<Vec<_>>().join("; ");
            Outcome::Failed { why: Failure::Lost, message: said }
        } else if fails(turn.refused.as_ref(), line) {
            failure::outcome(turn.refused.as_ref(), line, &turn.limits, self.asked.as_deref().unwrap_or_default())
        } else {
            Outcome::Done
        };
        self.end(outcome, out);
    }

    /// How large the window of the model is. An answer can come from several: the others worked for this one. The program
    /// gives a model it does not know the largest window, and only says `[1m]` of one it knows.
    fn window_in(&self, used: &Value) -> Option<u64> {
        let used = used.as_object()?;
        let own = self.model.as_deref().and_then(|model| {
            let is_own = |name: &str| name == model || name.strip_prefix(model).is_some_and(|end| end.starts_with('-'));
            used.iter().find(|(name, _)| is_own(name.trim_end_matches(LARGE)))
        });
        let (name, own) = own.or_else(|| used.iter().next().filter(|_| used.len() == 1))?;
        let most = self.most.filter(|_| !self.is_elsewhere && !name.ends_with(LARGE));
        let window = own["contextWindow"].as_u64().filter(|window| *window > 0)?;
        Some(most.map_or(window, |most| window.min(most)))
    }
}

/// Whether an answer ended otherwise than it should.
fn fails(refused: Option<&failure::Refused>, line: &Value) -> bool {
    refused.is_some() || line["is_error"] == true || line["subtype"].as_str().is_some_and(|how| how != "success")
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

/// What its models did between two of its counts, if anything. Each is of the whole conversation, whatever its process.
pub(super) fn since(told: &Value, now: &Value) -> Option<Usage> {
    let mut usage = Usage::default();
    for (model, now) in now.as_object()? {
        let told = &told[model];
        let more = |name: &str| now[name].as_u64().unwrap_or_default().saturating_sub(told[name].as_u64().unwrap_or(0));
        usage.input_tokens += more("inputTokens");
        usage.output_tokens += more("outputTokens");
        usage.cache_read_tokens += more("cacheReadInputTokens");
        usage.cache_write_tokens += more("cacheCreationInputTokens");
        *usage.cache_write_hour_tokens.get_or_insert_default() += more("cacheCreationEphemeral1hInputTokens");
        let cost = now["costUSD"].as_f64().unwrap_or_default() - told["costUSD"].as_f64().unwrap_or_default();
        *usage.cost_usd_equivalent.get_or_insert_default() += cost.max(0.0);
    }
    (1..=MOST).contains(&usage.tokens()).then_some(usage)
}

/// What a request left in the cache. The end of a conversation, which the next one needs most, is kept the least.
pub(super) fn caches(usage: &Value, out: &mut Out) {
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
