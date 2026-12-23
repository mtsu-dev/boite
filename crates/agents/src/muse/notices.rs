//! What Muse tells by itself, and what that makes of the turn.

use super::{Muse, State, account};
use crate::{
    Command, Event, Failure, Out, Outcome,
    read::{list, string, task, text},
};
use api::threads::Phase;
use serde_json::Value;

impl Muse {
    pub(super) fn notice(&mut self, method: &str, params: &Value, out: &mut Out) {
        let is_ours = |id: &Value, ours: Option<&str>| id.is_null() || id.as_str() == ours;
        if !is_ours(&params["sessionId"], self.name.as_deref()) {
            return;
        }
        let running = if let State::Running(turn) = &self.state { Some(turn.as_str()) } else { None };
        let is_current = running.is_some() && is_ours(&params["turnId"], running);
        match method {
            "usage/changed" => {
                // It can tell again of what it saw before the last time. At 0 it saw nothing of the plan yet.
                let seen = params["observedAtMs"].as_u64().unwrap_or_default();
                if seen > self.seen {
                    self.seen = seen;
                    out.event(Event::Limits(account::limits(params)));
                }
            }
            "session/modelChanged" => self.model = text(&params["modelId"]),
            "session/approvalModeChanged" => self.mode = text(&params["mode"]),
            "session/contextUsage" => {
                self.window = params["windowTokens"].as_u64();
                let tokens = params["usedTokens"].as_u64().unwrap_or_default();
                out.event(Event::Context { tokens, window: self.window });
            }
            "session/closed" => {
                let message = format!("Muse closed the conversation: {}", text(&params["reason"]));
                let is_idle = matches!(self.state, State::Ready | State::Shut);
                self.state = State::Shut;
                if !is_idle {
                    self.end(Outcome::Failed { why: Failure::Other, message }, out);
                }
            }
            "turn/started" => self.started(text(&params["turnId"])),
            "item/started" | "item/updated" | "item/completed" if params["item"]["kind"] == "compaction" => {
                self.compaction(&params["item"], out);
            }
            _ if running.is_none() => {}
            // A subagent asks in the name of a turn of its own.
            "approval/requested" | "approval/updated" => self.approval(method, params, out),
            "approval/resolved" => self.resolved(&params["approvalId"], out),
            "userInput/requested" => self.questions(params, out),
            "userInput/settled" => self.resolved(&params["userInputId"], out),
            _ if !is_current => {}
            "turn/completed" => self.completed(params, out),
            "turn/retryScheduled" | "turn/modelRetryScheduled" => {
                let detail = string(&params["reason"]).or_else(|| string(&params["errorKind"]));
                out.event(Event::Progress { phase: Phase::Retrying, detail });
            }
            "session/tokenUsage" => self.usage(params, out),
            "session/todoListChanged" => {
                let steps = list(&params["items"]).enumerate().filter(|(_, step)| step["status"] != "cancelled");
                out.event(Event::Tasks(steps.map(|step| task(step, "text")).collect()));
            }
            _ => self.item(method, params, out),
        }
    }

    /// One that Muse starts by itself is not what the person waits for.
    fn started(&mut self, turn: String) {
        let goes_on = self.turn.added.iter().any(|added| added.order == turn);
        if self.state != State::Starting || !goes_on && turn != self.turn.order {
            return;
        }
        if goes_on {
            // It has all that Muse took until then.
            self.turn.added.retain(|added| !added.is_taken && added.order != turn);
        }
        (self.state, self.turn.end) = (State::Running(turn), None);
    }

    fn completed(&mut self, params: &Value, out: &mut Out) {
        let end = match params["terminal"].as_str() {
            Some("completed") => Outcome::Done,
            Some("cancelled") => Outcome::Stopped,
            _ => account::failed(&params["error"], &text(&params["reason"])),
        };
        if end == Outcome::Done {
            let point = string(&params["turnId"]);
            out.event(Event::Session { id: self.name.clone().unwrap_or_default(), resume_at: point });
        }
        if self.turn.added.is_empty() {
            return self.over(end, out);
        }
        if end == Outcome::Stopped {
            self.waiting.insert(0, Command::Interrupt);
        }
        (self.state, self.turn.end) = (State::Starting, Some(end));
    }
}
