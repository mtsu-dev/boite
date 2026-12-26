//! What becomes of the conversation on screen, and of its box, when the core answers about it.

use super::{App, Shown};
use crate::{
    back,
    drafts::Instead,
    files::Given,
    store::{Conversation, Message, Said},
};
use api::{MessageId, ThreadId, messages::Attachment};

impl App {
    /// Says whether it is on screen: the answer may come after the person went elsewhere.
    pub(super) fn opened(&mut self, open: Box<Conversation>) -> bool {
        let here = self.shown == Shown::Thread(open.thread);
        if here {
            self.store.open(*open);
            self.plans();
        }
        here
    }

    pub(super) fn taken_back(&mut self, open: Box<Conversation>, prompt: &str, files: Vec<Attachment>) {
        let shown = Shown::Thread(open.thread);
        self.opened(open);
        self.give_back(shown, prompt, files);
    }

    /// The prompt of the box takes the place of the one that went.
    pub(super) fn replaced(&mut self, thread: ThreadId, answer: Result<Box<Conversation>, String>) {
        let written = self.composer.drafts.of(Shown::Thread(thread));
        match answer {
            Ok(open) => {
                let prompt = written.leave();
                written.send(prompt, false);
                if self.opened(open) {
                    self.timeline.go_to_end();
                }
            }
            Err(reason) => {
                if let Some(Instead::Sent(_, going)) = &mut written.instead {
                    *going = false;
                }
                self.store.problems.say(reason);
            }
        }
    }

    /// Puts what was sent back in the box, with its files.
    pub(super) fn give_back(&mut self, shown: Shown, prompt: &str, files: Vec<Attachment>) {
        self.composer.drafts.of(shown).restore(prompt);
        let files = files.into_iter().map(|file| Given::Sent(Box::new(file))).collect();
        self.composer.attach(&self.link, shown, files);
    }

    pub(super) fn prepend(&mut self, thread: ThreadId, older: Vec<Message>, before: Option<MessageId>) {
        if self.shown == Shown::Thread(thread) {
            self.timeline.shifted(older.len());
        }
        self.store.said(thread, Said::Older(older, before));
        self.plans();
    }

    /// The answer goes away, and its prompt is sent once more.
    pub(super) fn again(&mut self, open: Box<Conversation>, prompt: String, files: Vec<Attachment>) {
        back::again(&self.link, open.thread, prompt, files);
        if self.opened(open) {
            self.timeline.go_to_end();
        }
    }
}
