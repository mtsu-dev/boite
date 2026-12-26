//! What Muse is told, each thing once it can take it.

use super::{Added, Asked, MAKER, Muse, State, launch::posture};
use crate::{Command, Event, Out, Outcome, Prompt, uuid};
use api::threads::Phase;
use serde_json::{Value, json};
use std::mem::replace;

impl Muse {
    /// Goes on with the conversation, with a copy of its beginning, or starts one.
    pub(super) fn enter(&mut self, out: &mut Out) {
        let (method, params) = match (&self.name, &self.session.resume_at) {
            (None, _) => {
                let mode = posture(self.session.permission_mode).0;
                let (id, cwd) = (uuid('7'), &self.session.cwd);
                let mut params = json!({ "sessionId": id, "workspaceRoot": cwd, "approvalMode": mode });
                if let Some(model) = self.session.asked_model() {
                    (params["modelId"], params["providerId"]) = (json!(model), json!(MAKER));
                }
                ("session/start", params)
            }
            (Some(_), None) => ("session/resume", json!({ "excludeItems": true })),
            (Some(_), Some(turn)) => {
                ("session/fork", json!({ "cutPoint": { "lastTurnId": turn }, "excludeItems": true }))
            }
        };
        self.step = method.into();
        self.order(method, params, Asked::Open, out);
    }

    /// Tells Muse whatever it can take now.
    pub(super) fn go_on(&mut self, out: &mut Out) {
        while let Some(next) = self.waiting.first() {
            let (is_prompt, starts) = (matches!(next, Command::Prompt(_)), starts(next));
            match self.state {
                State::Opening | State::Changing | State::Starting => return,
                State::Shut | State::Running(_) | State::Compacting if starts => return,
                State::Shut | State::Ready | State::Running(_) | State::Compacting => {}
            }
            if is_prompt && self.changes(out) {
                return;
            }
            let command = self.waiting.remove(0);
            match (command, self.state.clone()) {
                (Command::Prompt(prompt), _) => self.start(prompt, out),
                (Command::Compact, _) => {
                    self.order("session/compact", json!({}), Asked::Compact, out);
                    (self.state, self.turn.is_compaction) = (State::Compacting, true);
                }
                (Command::Steer(prompt), State::Running(turn)) => {
                    let kept = Prompt { added: prompt.added, ..Prompt::default() };
                    let more = json!({ "expectedTurnId": turn, "input": input(prompt) });
                    let order = uuid('7');
                    self.named(order.clone(), "turn/steer", more, Asked::Steer(order.clone()), out);
                    self.turn.added.push(Added { order, prompt: kept, is_taken: false });
                }
                (Command::Interrupt, State::Running(turn)) => {
                    self.order("turn/interrupt", json!({ "turnId": turn }), Asked::Nothing, out);
                }
                // Nothing stops a summary. The person goes on, and the next prompt waits for it.
                (Command::Interrupt, State::Compacting) if self.turn.is_compaction => {
                    self.end(Outcome::Stopped, out);
                }
                // The turn they were for is over.
                (Command::Steer(prompt), _) => out.untold(&prompt),
                (Command::Interrupt | Command::Answer { .. }, _) => {}
            }
        }
    }

    /// Changes what the conversation has and the next turn should not, one thing at a time.
    fn changes(&mut self, out: &mut Out) -> bool {
        let mode = posture(self.session.permission_mode).0;
        let tried = &mut self.turn.tried;
        if self.mode != mode && !replace(&mut tried.0, true) {
            self.order("session/setApprovalMode", json!({ "mode": mode }), Asked::Mode(mode.into()), out);
        } else if let Some(model) = self.session.asked_model().filter(|model| *model != self.model).map(String::from)
            && !replace(&mut tried.1, true)
        {
            let which = json!({ "model": { "modelId": model, "providerId": MAKER } });
            self.order("session/setModel", which, Asked::Model(model), out);
        } else {
            return false;
        }
        self.state = State::Changing;
        true
    }

    fn start(&mut self, prompt: Prompt, out: &mut Out) {
        let shown = Some(prompt.text.clone()).filter(|text| !text.is_empty());
        let mut turn = json!({ "input": input(prompt) });
        if let Some(text) = shown {
            turn["displayText"] = json!(text);
        }
        if let Some(effort) = &self.session.effort {
            turn["reasoningEffort"] = json!(effort);
        }
        self.turn.order = uuid('7');
        self.named(self.turn.order.clone(), "turn/start", turn, Asked::Turn, out);
        out.event(Event::phase(Phase::Waiting));
        self.state = State::Starting;
    }
}

/// Whether it is what a turn starts with.
pub(super) fn starts(command: &Command) -> bool {
    match command {
        Command::Prompt(_) | Command::Compact => true,
        Command::Steer(_) | Command::Interrupt | Command::Answer { .. } => false,
    }
}

fn input(prompt: Prompt) -> Vec<Value> {
    let (text, images) = prompt.split();
    let text = Some(text).filter(|text| !text.is_empty()).map(|text| json!({ "type": "text", "text": text }));
    let image = |(mime_type, data)| json!({ "type": "image", "base64Data": data, "mediaType": mime_type });
    text.into_iter().chain(images.into_iter().map(image)).collect()
}
