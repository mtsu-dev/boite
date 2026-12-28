//! What Muse tells by itself, and what that makes of the turn.

use super::{Muse, State, Turn, account};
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
        let turns = [&params["turnId"], &params["item"]["turnId"]];
        let is_current = running.is_some() && turns.into_iter().all(|turn| is_ours(turn, running));
        match method {
            "usage/changed" => {
                let seen = params["observedAtMs"].as_u64().unwrap_or_default();
                let limits = account::limits(params);
                // It is 0 until something was seen of the plan.
                if seen > 0 && seen >= self.seen && !limits.windows.is_empty() {
                    self.seen = seen;
                    out.event(Event::Limits(limits));
                }
            }
            "session/modelChanged" => self.model = text(&params["modelId"]),
            "session/approvalModeChanged" => self.mode = text(&params["mode"]),
            "session/contextUsage" => {
                self.window = params["windowTokens"].as_u64();
                let tokens = params["usedTokens"].as_u64().unwrap_or_default();
                out.event(Event::Context { tokens, window: self.window, breakdown: None });
            }
            "session/closed" => {
                let reason = string(&params["reason"]).unwrap_or_else(|| "no reason given".into());
                let message = format!("Muse closed the session: {reason}");
                let is_idle = matches!(self.state, State::Ready | State::Shut);
                self.state = State::Shut;
                if !is_idle {
                    self.end(Outcome::Failed { why: Failure::Other, message }, out);
                }
            }
            "turn/started" => self.started(text(&params["turnId"]), out),
            "item/started" | "item/updated" | "item/completed" if params["item"]["kind"] == "compaction" => {
                self.compaction(&params["item"], out);
            }
            _ if running.is_none() => {}
            // A subagent asks in the name of a turn of its own.
            "approval/requested" | "approval/updated" => self.approval(method, params, out),
            "approval/resolved" => self.decided(params, out),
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

    fn started(&mut self, turn: String, out: &mut Out) {
        // It starts one by itself, for something it watches or that was to happen now.
        if self.state == State::Ready {
            (self.state, self.turn) = (State::Running(turn), Turn::default());
            return out.event(Event::Begin { text: "Background work finished".into(), label: None, is_wake: false });
        }
        let goes_on = self.turn.added.iter().any(|added| added.order == turn);
        if self.state != State::Starting || !goes_on && turn != self.turn.order {
            return;
        }
        if goes_on {
            // It has all that Muse took until then.
            let has = self.turn.added.extract_if(.., |added| added.is_taken || added.order == turn);
            out.events.extend(has.filter_map(|added| added.prompt.added).map(Event::Taken));
        }
        (self.state, self.turn.end) = (State::Running(turn), None);
    }

    fn completed(&mut self, params: &Value, out: &mut Out) {
        let end = match params["terminal"].as_str() {
            Some("completed") => Outcome::Done,
            Some("cancelled") => Outcome::Stopped,
            _ => account::failed(&params["error"], &text(&params["reason"])),
        };
        // What it says of the whole turn is what counts.
        if params["usage"].is_object() {
            self.turn.used = account::used(&params["usage"]);
            out.event(Event::Usage(self.turn.used));
        }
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
