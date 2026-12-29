//! What just left the box: where it shows until the conversation has it.

use super::written::Written;
use crate::store::{Conversation, Message};
use api::{
    MessageId,
    composer::Queued,
    messages::{Part, Role},
};

/// One that begins a turn, for its conversation had nothing to do.
pub(super) struct Went {
    id: String,
    /// The last message there was: it comes after that.
    pub(super) after: Option<MessageId>,
}

/// Whether a message says this. A long one may be a part of itself only.
fn says(message: &Message, prompt: &str) -> bool {
    let is = |part: &Part| matches!(part, Part::Text(said) if said.omitted.is_some() || said.text.contains(prompt));
    message.head.role == Role::User && (prompt.is_empty() || message.parts.iter().any(is))
}

impl Written {
    /// This one, which was just [sent](Self::send), begins a turn after that message.
    pub fn goes(&mut self, id: String, after: Option<MessageId>) {
        self.went.push(Went { id, after });
    }

    /// The core has what was sent.
    pub(super) fn arrives(&mut self) {
        let leaving = &self.leaving;
        self.went.retain(|went| leaving.iter().any(|item| item.id == went.id));
    }

    fn is_there(&self, item: &Queued, open: &Conversation) -> bool {
        self.went.iter().find(|went| went.id == item.id).is_some_and(|went| {
            let from = went.after.and_then(|after| open.item(after)).map_or(0, |last| last + 1);
            open.messages[from..].iter().any(|message| says(message, &item.text))
        })
    }

    /// What begins a turn and does not show in its conversation yet, which may not be here either.
    pub(super) fn going(&self, open: Option<&Conversation>) -> impl Iterator<Item = &Queued> {
        let rests = self.queued.is_empty() && open.is_none_or(|open| open.running().is_none());
        let begins = |item: &&Queued| self.went.iter().any(|went| went.id == item.id);
        let hidden = move |item: &&Queued| open.is_none_or(|open| !self.is_there(item, open));
        self.leaving.iter().filter(move |_| rests).filter(begins).filter(hidden)
    }

    /// What waits, in its order. While an agent is at work in the conversation, also what the core has yet to hear of: over
    /// a slow link that is seconds, in which it would be nowhere. With no core, all of that but for what is `going`.
    pub fn waits(&self, open: Option<&Conversation>, going: Option<&[Queued]>) -> Vec<&Queued> {
        let at_work = open.is_some_and(|open| open.running().is_some());
        let is_shown = |item: &Queued| match going {
            Some(going) => going.iter().any(|going| going.id == item.id),
            None => !at_work,
        };
        let leaves = |item: &&Queued| !is_shown(item) && open.is_none_or(|open| !self.is_there(item, open));
        self.queued.iter().chain(self.leaving.iter().filter(leaves)).collect()
    }
}
