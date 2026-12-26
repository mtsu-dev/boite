//! What becomes of the conversation on screen, and of its box, when the core answers about it.

use super::{App, Shown};
use crate::{
    back,
    files::Given,
    composer::put_caret,
    store::{Conversation, Message, Said},
    undo::Offer,
};
use api::{MessageId, ThreadId, composer::Queued, messages::Attachment};
use egui::Context;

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

    /// The prompt that left the box takes the place of the one that went.
    pub(super) fn replaced(
        &mut self,
        thread: ThreadId,
        message: MessageId,
        prompt: Queued,
        answer: Result<Box<Conversation>, String>,
    ) {
        let written = self.composer.drafts.of(Shown::Thread(thread));
        match answer {
            Ok(open) => {
                written.replaced(prompt);
                if self.opened(open) {
                    self.timeline.go_to_end();
                }
            }
            Err(reason) => {
                written.not_replaced(message, prompt);
                self.store.problems.say(reason);
            }
        }
    }

    /// Sets what is written aside and says so, or takes back what was once the box is empty.
    pub(super) fn set_aside(&mut self, ctx: &Context) {
        let shown = self.shown;
        if shown.thread().is_none() && shown.draft().is_none() {
            return;
        }
        let (left, problem) = self.composer.drafts.set_aside(shown);
        let Some(empty) = left else { return };
        put_caret(ctx, self.composer.drafts.of(shown).text.chars().count());
        self.offered.take_if(|(offer, ..)| offer.is_aside());
        if empty {
            let keys = self.store.chords.label("stash", self.words.french);
            self.offer(ctx, Offer::aside(self.words, keys, shown));
        }
        problem.into_iter().for_each(|why| self.store.problems.say(why));
    }

    /// The same from the notice, which may still be there once the person went elsewhere or wrote something.
    pub(super) fn unstash(&mut self, ctx: &Context, shown: Shown) {
        if self.shown == shown && self.composer.is_blank(shown) {
            self.set_aside(ctx);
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
