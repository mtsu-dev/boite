//! From which message on nobody read, while a person has not come to the end of it.

use super::{Place, Timeline};
use crate::{sheet::Setter, store::Conversation, texts::Text};
use api::{MessageId, ThreadId};

const ONE: Text = Text("1 new message", "1 nouveau message");
const SEVERAL: Text = Text("{} new messages", "{} nouveaux messages");

#[derive(Default)]
pub(super) struct Unread {
    pub first: Option<MessageId>,
    /// The last message that was seen at the end.
    last: Option<MessageId>,
}

impl Timeline {
    /// A conversation comes on screen, at the first of the messages that nobody read when there are some.
    pub fn opens(&mut self, thread: ThreadId, first: Option<MessageId>) {
        if first.is_some() || self.thread != Some(thread) {
            self.unread = Unread { first, last: None };
            self.goal = first;
        }
    }

    /// What is read as a person moves and as messages come. Says whether the line moved.
    pub(super) fn read(&mut self, open: &Conversation, seen: &[(usize, f32)], moved: f32, was: Place) -> bool {
        let (first, unread) = (self.unread.first, &mut self.unread);
        let Some(last) = open.messages.last().map(|last| last.head.id) else { return false };
        if self.place == Place::End {
            let grew = unread.last.is_some_and(|before| before != last);
            if grew || moved < 0.0 || (was != Place::End && moved != 0.0) {
                unread.first = None;
            }
            unread.last = Some(last);
        } else if first.is_none() {
            let next = unread.last.and_then(|last| open.item(last)).map_or(open.messages.len(), |item| item + 1);
            for (item, message) in open.messages.iter().enumerate().skip(next) {
                if seen.iter().any(|(shown, _)| *shown == item) {
                    unread.last = Some(message.head.id);
                } else {
                    unread.first = Some(message.head.id);
                    break;
                }
            }
        }
        unread.first != first
    }

    /// How many came that nobody read.
    pub(super) fn news(&self, set: &Setter, open: &Conversation) -> Option<String> {
        match self.shapes.1.count(open.item(self.unread.first?)?) {
            0 => None,
            1 => Some(set.words.say(ONE).into()),
            count => Some(set.words.fill(SEVERAL, count)),
        }
    }
}
