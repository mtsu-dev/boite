//! A turn of pi: what it is told and when, how it is stopped, and when it is over.

use super::{
    Asked, Pi, State,
    models::{self, Pair},
};
use crate::{
    Attachment, Command, Event, Failure, Out, Outcome, Prompt,
    read::{string, text, words},
};
use api::{messages::Part, threads::Phase};
use serde_json::{Value, json};
use std::mem::take;

impl Pi {
    /// Tells pi whatever it can take now.
    pub(super) fn go_on(&mut self, out: &mut Out) {
        while let Some(next) = self.waiting.first() {
            let (starts, state) = (starts(next), self.state);
            match state {
                State::Shut if starts => {
                    self.state = State::Opening;
                    return self.order("get_state", json!({}), Asked::Opened, out);
                }
                State::Opening | State::Starting => return,
                State::Running | State::Compacting | State::Counting if starts => return,
                State::Ready if starts && self.changes(out) => return,
                _ => {}
            }
            match self.waiting.remove(0) {
                Command::Prompt(prompt) => {
                    self.order("prompt", said(prompt), Asked::Prompt, out);
                    out.event(Event::phase(Phase::Waiting));
                    self.state = State::Starting;
                }
                Command::Compact => {
                    self.order("compact", json!({}), Asked::Compact, out);
                    self.state = State::Compacting;
                }
                Command::Steer(prompt) if self.takes(&prompt) => {
                    let kept = Prompt { added: prompt.added, ..Prompt::default() };
                    let more = said(prompt);
                    self.turn.added.extend(kept.added.map(|mark| (mark, text(&more["message"]))));
                    self.order("steer", more, Asked::Steer(kept), out);
                    self.turn.is_steered = true;
                }
                Command::Steer(prompt) => out.untold(&prompt),
                Command::Interrupt | Command::Answer { .. } => {}
            }
        }
    }

    /// Whether the run takes what is added: pi would begin another with it once this one is over, and drops an image
    /// that its model cannot see.
    fn takes(&self, prompt: &Prompt) -> bool {
        self.state == State::Running
            && !self.turn.is_stopped
            && (!has_images(prompt) || models::reads_images(&self.model) != Some(false))
    }

    /// Changes what pi runs and the next turn should not, one thing at a time. A prompt it cannot read ends here.
    fn changes(&mut self, out: &mut Out) -> bool {
        if let Some(asked) = self.session.asked_model().map(String::from)
            && self.on.0 != self.session.model
        {
            let named = self.session.vendor.as_deref().and_then(|vendor| Pair::served(vendor, &asked));
            match named.or_else(|| Pair::guessed(&asked)) {
                // The next model keeps the level it finds, where the settings of pi have none for it.
                Some(pair) => {
                    if !self.asks(self.own.clone(), out) {
                        self.runs(pair, out);
                    }
                }
                None => {
                    let why = format!("pi cannot switch to the model {asked}: its id is not <provider>/<id>");
                    self.refuse(why, out);
                }
            }
            return true;
        }
        let images = matches!(self.waiting.first(), Some(Command::Prompt(prompt)) if has_images(prompt));
        if images && !self.turn.is_seen {
            self.state = State::Opening;
            self.order("get_state", json!({}), Asked::Seen, out);
            return true;
        }
        if images && models::reads_images(&self.model) == Some(false) {
            let name = [words(&self.model["name"]), self.session.model.as_deref().unwrap_or_default(), "pi's model"];
            let name = name.into_iter().find(|name| !name.is_empty()).unwrap_or_default();
            self.refuse(format!("{name} takes no images: send the prompt without them"), out);
            return true;
        }
        self.asks(self.session.effort.clone().or(self.own.clone()), out)
    }

    /// Asks for a level, unless pi has it.
    fn asks(&mut self, level: Option<String>, out: &mut Out) -> bool {
        let is_new = |level: &String| self.level.as_ref() != Some(&models::bounded(&self.model, level));
        let Some(level) = level.filter(is_new) else { return false };
        self.state = State::Opening;
        self.order("set_thinking_level", json!({ "level": level }), Asked::Level(level), out);
        true
    }

    /// The level it says it has. One that Boite did not ask for is its own.
    pub(super) fn thinks(&mut self, level: Option<String>) {
        let Some(level) = level.filter(|level| self.level.as_ref() != Some(level)) else { return };
        let is_asked = self.asked.values().any(|asked| match asked {
            Asked::Level(asked) | Asked::Tuned(asked, _) => models::bounded(&self.model, asked) == level,
            _ => false,
        });
        if !is_asked {
            self.own = Some(level.clone());
        }
        self.level = Some(level);
    }

    pub(super) fn tunes(&mut self, level: String, is_own: bool, out: &mut Out) {
        self.order("set_thinking_level", json!({ "level": level }), Asked::Tuned(level, is_own), out);
    }

    /// Whether it can go back to its own level: it said which, or never left it.
    pub(super) fn knows_own(&self) -> bool {
        self.own.is_some() || self.level.is_none()
    }

    /// The prompt that waits is not for this model.
    fn refuse(&mut self, message: String, out: &mut Out) {
        self.waiting.remove(0);
        self.end(failed(message), out);
    }

    pub(super) fn stop(&mut self, out: &mut Out) {
        self.waiting.retain(|command| !starts(command));
        match self.state {
            State::Starting | State::Running => {
                self.turn.is_stopped = true;
                self.cancel_all(out);
                // It would go on with what was added.
                let (order, to) =
                    if self.turn.is_steered { ("clear_queue", Asked::Cleared) } else { ("abort", Asked::Aborted) };
                self.order(order, json!({}), to, out);
            }
            State::Counting => self.end(Outcome::Stopped, out),
            // It is ended.
            State::Compacting => {}
            // pi has not even heard of the turn.
            State::Opening | State::Shut | State::Ready => {
                self.turn.is_stopped = true;
                self.over(Outcome::Stopped, out);
            }
        }
    }

    /// The run is over.
    pub(super) fn settle(&mut self, out: &mut Out) {
        match self.state {
            State::Starting => self.turn.is_settled = true,
            State::Running if self.turn.is_stopped => self.end(Outcome::Stopped, out),
            State::Running => {
                self.state = State::Counting;
                self.order("get_session_stats", json!({}), Asked::Stats, out);
            }
            State::Opening | State::Shut | State::Ready | State::Compacting | State::Counting => {}
        }
    }

    /// What is in the window at the end of a turn, and the file the conversation is in.
    pub(super) fn counted(&mut self, told: &Value, out: &mut Out) {
        if self.state != State::Counting {
            return;
        }
        let used = &told["contextUsage"];
        if let Some(tokens) = used["tokens"].as_u64() {
            out.event(Event::Context { tokens, window: used["contextWindow"].as_u64(), breakdown: None });
        }
        let outcome = self.outcome();
        if let Some(file) = string(&told["sessionFile"]).filter(|_| outcome == Outcome::Done) {
            out.event(Event::Wrote(file));
        }
        self.end(outcome, out);
    }

    /// What the run came to, which is over.
    pub(super) fn outcome(&mut self) -> Outcome {
        self.turn.error.take().map_or(Outcome::Done, failed)
    }

    pub(super) fn compacted(&mut self, told: Result<Value, String>, out: &mut Out) {
        if self.state != State::Compacting {
            return;
        }
        match told {
            Ok(told) => {
                self.uses(&told["usage"], out);
                self.summed(&told, false, out);
            }
            Err(why) if ["Nothing to compact", "Already compacted"].iter().any(|start| why.starts_with(start)) => {
                out.event(Event::part(Part::Notice { notice: json!({ "kind": "nothing_to_compact" }), detail: why }));
            }
            Err(why) => return self.end(failed(why), out),
        }
        self.state = State::Running;
        self.settle(out);
    }

    /// pi cannot run what is asked of it.
    pub(super) fn shut(&mut self, message: String, out: &mut Out) {
        self.waiting.retain(|command| !starts(command));
        self.over(failed(message), out);
        self.state = State::Shut;
    }

    /// The turn is over, and pi is there for another.
    pub(super) fn end(&mut self, outcome: Outcome, out: &mut Out) {
        self.state = State::Ready;
        self.over(outcome, out);
    }

    fn over(&mut self, outcome: Outcome, out: &mut Out) {
        let turn = take(&mut self.turn);
        let outcome = if turn.is_stopped { Outcome::Stopped } else { outcome };
        out.events.extend(turn.dialogs.into_keys().map(Event::Withdraw));
        for command in take(&mut self.waiting) {
            match command {
                Command::Steer(prompt) => out.untold(&prompt),
                Command::Prompt(_) | Command::Compact => self.waiting.push(command),
                Command::Interrupt | Command::Answer { .. } => {}
            }
        }
        self.turn.is_shorter = turn.is_shorter;
        // Else it was a run of pi's own. The turn the core has is that of the prompt that waits for its end.
        if self.waiting.is_empty() {
            out.event(Event::Done(outcome));
        }
    }
}

/// Whether it is what a turn starts with.
fn starts(command: &Command) -> bool {
    matches!(command, Command::Prompt(_) | Command::Compact)
}

pub(super) fn failed(message: String) -> Outcome {
    let says = |signs: &[&str]| signs.iter().any(|sign| message.contains(sign));
    let why = if says(&["No API key found", "401 ", "authentication_error", "invalid x-api-key"]) {
        Failure::SignedOut
    } else if says(&["usage limit", "quota exceeded"]) {
        Failure::Limit { resets_at: None }
    } else if says(&["429 ", "500 ", "502 ", "503 ", "529 ", "overloaded", "Overloaded"]) {
        Failure::Busy
    } else {
        Failure::Other
    };
    Outcome::Failed { why, message }
}

fn has_images(prompt: &Prompt) -> bool {
    prompt.attachments.iter().any(|attachment| matches!(attachment, Attachment::Image { .. }))
}

fn said(prompt: Prompt) -> Value {
    let (text, images) = prompt.split();
    let image = |(mime_type, data)| json!({ "type": "image", "data": data, "mimeType": mime_type });
    let images: Vec<Value> = images.into_iter().map(image).collect();
    if images.is_empty() { json!({ "message": text }) } else { json!({ "message": text, "images": images }) }
}
