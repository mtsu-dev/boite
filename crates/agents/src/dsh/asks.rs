//! What dsh waits for: a yes to a call, or answers to its questions.
//!
//! It asks several questions at once, and has their answers together. Each is a card, and the next comes once the one
//! before is answered.

use super::{Dsh, State};
use crate::{
    About, Ask, Event, Out, Reply,
    command::{LATER, in_words},
    read::{list, options, string, text, words},
    rpc,
};
use api::threads::{PermissionMode, Phase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::mem::take;

/// A request that waits for its answer.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Card {
    id: Value,
    about: Wait,
}

#[derive(Debug, Serialize, Deserialize)]
enum Wait {
    Approval,
    /// Its own name for them, those nobody saw yet after the one that is shown, and what was said to the others.
    Questions {
        name: String,
        left: Vec<Value>,
        answers: Vec<Value>,
    },
}

impl Card {
    fn cancel(self, out: &mut Out) {
        let answer = match self.about {
            Wait::Approval => json!({ "outcome": "cancelled" }),
            Wait::Questions { .. } => json!({ "cancelled": true }),
        };
        rpc::answer(out, &self.id, answer);
    }
}

impl Dsh {
    pub(super) fn asks(&mut self, id: &Value, method: &str, params: &Value, out: &mut Out) {
        let is_approval = method == "approval/request";
        let questions: Vec<Value> = list(&params["questions"]).cloned().collect();
        let about = if is_approval {
            Wait::Approval
        } else {
            Wait::Questions { name: text(&params["requestId"]), left: questions, answers: vec![] }
        };
        let card = Card { id: id.clone(), about };
        let is_heard = matches!(self.state, State::Starting | State::Running) && !self.turn.is_stopped;
        if !is_heard || self.id.as_deref() != params["sessionId"].as_str() {
            return card.cancel(out);
        }
        if !is_approval {
            return self.question(card, out);
        }
        // Nobody is to be asked in these.
        if matches!(self.session.permission_mode, PermissionMode::Plan | PermissionMode::DontAsk) {
            return rpc::answer(out, id, json!({ "outcome": "rejected" }));
        }
        let input = self.turn.calls.get(words(&params["callId"])).map_or(Value::Null, |call| call.input.clone());
        let description = string(&params["reason"]).filter(|reason| !reason.is_empty());
        let about = About::Permission { tool: text(&params["toolName"]), input, description, path: None };
        self.shows(id.to_string(), card, about, out);
    }

    /// The next question of a request, or its answer once there is none left.
    fn question(&mut self, card: Card, out: &mut Out) {
        let Wait::Questions { left, answers, .. } = &card.about else { return };
        let Some(asked) = left.first() else {
            // One without any is nothing to answer.
            if answers.is_empty() {
                return card.cancel(out);
            }
            return rpc::answer(out, &card.id, json!({ "answers": answers }));
        };
        if words(&asked["question"]).is_empty() {
            return card.cancel(out);
        }
        let texts = ["header", "question", "detail"].map(|name| words(&asked[name]));
        let about = About::Question {
            text: texts.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n"),
            options: options(asked),
            allow_text: asked["intent"]["kind"] != "approval",
            multiple: asked["multiSelect"] == true,
            // dsh says what a question is for where it asks itself: an approval, or a plan to review.
            waits: !asked["intent"].is_null(),
        };
        let id = format!("{} {}", card.id, answers.len());
        self.shows(id, card, about, out);
    }

    fn shows(&mut self, id: String, card: Card, about: About, out: &mut Out) {
        self.turn.cards.insert(id.clone(), card);
        out.event(Event::Ask(Box::new(Ask { id, about })));
        out.event(Event::phase(Phase::Waiting));
    }

    pub(super) fn reply(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        let Some(mut card) = self.turn.cards.remove(ask) else { return };
        match (&mut card.about, reply) {
            (Wait::Approval, reply) => {
                let is_allowed = matches!(reply, Reply::Allow { .. });
                let outcome = if is_allowed { "allowed-once" } else { "rejected" };
                rpc::answer(out, &card.id, json!({ "outcome": outcome }));
            }
            (Wait::Questions { left, answers, .. }, Reply::Answered(answer)) => {
                let asked = left.remove(0);
                let mut said = json!({ "id": asked["id"], "selected": answer.option_ids });
                // dsh takes a choice with words for a refusal where it asks itself: only the card says whose a bare one
                // is. Words to a plan go to its model as the user's feedback, so they do say it.
                let is_bare = !asked["intent"].is_null() && answer.text.as_deref().unwrap_or_default().is_empty();
                if let Some(text) = in_words(&answer).filter(|_| !is_bare) {
                    said["custom"] = json!(text);
                }
                answers.push(said);
                self.question(card, out);
            }
            (Wait::Questions { left, answers, .. }, Reply::Later) => {
                answers.push(json!({ "id": left.remove(0)["id"], "selected": [], "custom": LATER }));
                self.question(card, out);
            }
            (Wait::Questions { .. }, Reply::Allow { .. } | Reply::Deny | Reply::Skipped) => card.cancel(out),
        }
    }

    /// dsh no longer waits for these.
    pub(super) fn withdraw(&mut self, name: &Value, out: &mut Out) {
        let is_it = |card: &Card| matches!(&card.about, Wait::Questions { name: known, .. } if known == words(name));
        for (id, card) in self.turn.cards.extract_if(.., |_, card| is_it(card)) {
            card.cancel(out);
            out.event(Event::Withdraw(id));
        }
    }

    /// Nobody is to answer any more.
    pub(super) fn cancel_all(&mut self, out: &mut Out) {
        for (id, card) in take(&mut self.turn.cards) {
            card.cancel(out);
            out.event(Event::Withdraw(id));
        }
    }
}
