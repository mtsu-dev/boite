//! What Codex has to do before it opens a conversation, and what becomes of one that does not.

use super::{Asked, Codex, State};
use crate::{
    Command, Event, Failure, Out, Outcome,
    read::{string, text},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// How long Codex has to read its settings.
pub(super) const READS: Duration = Duration::from_secs(10);
/// How long a prompt that may name a skill waits for the list of them. Without it, it goes as it was written.
pub(super) const LISTS: Duration = Duration::from_secs(5);
const UNREAD: &str = "Codex did not read its settings";
/// How long it has to end once it refused to start.
pub(super) const ENDS: Duration = Duration::from_secs(2);

/// How far it is.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) enum Step {
    #[default]
    Greeted,
    /// It was asked for its settings. Without them, the conversation opens as if there were none.
    Settings,
    /// It refused to start, for this reason. It may say a better one as it ends, or start the next time.
    Refused(String),
    Over,
}

impl Codex {
    pub(super) fn awaited(&self) -> Option<(String, Duration)> {
        match &self.step {
            _ if self.state == State::Shut => None,
            Step::Settings => Some((UNREAD.into(), READS)),
            Step::Refused(why) => Some((why.clone(), ENDS)),
            Step::Greeted | Step::Over if self.waits_for_skills() => {
                Some(("Codex did not list its skills".into(), LISTS))
            }
            Step::Greeted | Step::Over => None,
        }
    }

    /// The conversation is there. An older Codex copies all of one that was to end at a turn, and does not say so.
    pub(super) fn opened(&mut self, opened: &Value, out: &mut Out) {
        let id = text(&opened["thread"]["id"]);
        (self.served, self.is_direct) = (string(&opened["model"]), opened["modelProvider"] == "openai");
        if self.session.resume_at.is_none() {
            return self.is_open(id, out);
        }
        let last = json!({ "threadId": id, "limit": 1, "sortDirection": "desc", "itemsView": "summary" });
        self.rpc.ask(out, "thread/turns/list", last, Asked::Copied(id));
    }

    pub(super) fn copied(&mut self, id: String, listed: &Value, out: &mut Out) {
        if listed["data"][0]["id"].as_str() == self.session.resume_at.as_deref() {
            return self.is_open(id, out);
        }
        if self.thread.as_ref() != Some(&id) {
            self.rpc.ask(out, "thread/archive", json!({ "threadId": id }), Asked::Nothing);
        }
        self.state = State::Shut;
        let message = "Codex did not say that the conversation ends where it should".into();
        self.over(Outcome::Failed { why: Failure::Lost, message }, out);
    }

    fn is_open(&mut self, id: String, out: &mut Out) {
        (self.state, self.thread, self.session.resume_at) = (State::Ready, Some(id.clone()), None);
        out.event(Event::Session { id, resume_at: None });
    }

    /// The next prompt may name a skill, and the last list of them is still to come.
    pub(super) fn waits_for_skills(&self) -> bool {
        let first = if let Some(Command::Prompt(prompt)) = self.waiting.first() { &*prompt.text } else { "" };
        self.state == State::Ready && first.trim_start().starts_with('/') && self.skill_lists.0 != self.skill_lists.1
    }

    pub(super) fn go_without(&mut self, out: &mut Out) {
        if self.waits_for_skills() {
            self.skill_lists.1 = self.skill_lists.0;
            return self.go_on(out);
        }
        let why = match &self.step {
            Step::Refused(why) => why,
            // The servers of the person would start, for nobody can name them.
            _ if self.session.bare => UNREAD,
            _ => return self.answer(Asked::Config, Ok(Value::Null), out),
        };
        let outcome = self.failed(&json!({ "message": why }));
        self.state = State::Shut;
        self.over(outcome, out);
    }
}
