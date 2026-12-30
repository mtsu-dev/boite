//! What becomes of the conversation on screen, and of its box, when the core answers about it.

use super::{App, Shown};
use crate::{
    back::{self, Prompt},
    composer::put_caret,
    files::Given,
    pictures,
    store::{Conversation, Older, Said},
    texts::Text,
    undo::Offer,
    web::points,
};
use api::{MessageId, ThreadId, composer::Queued, messages::Attachment};
use egui::Context;

const NOT_ASIDE: Text = Text(
    "This draft contains element references and cannot be stashed. Send it or remove the references first.",
    "Ce brouillon contient des références et ne peut pas être mis de côté. Envoyez-le ou retirez les références.",
);

impl App {
    /// Says whether it is on screen: the answer may come after the person went elsewhere.
    pub(super) fn opened(&mut self, ctx: &Context, mut open: Box<Conversation>) -> bool {
        if let Some(moved) = open.moved.take() {
            self.toasts.files = moved.told(self.words);
            moved.failed(self.words).into_iter().for_each(|why| self.store.problems.say(why));
        }
        let here = self.shown == Shown::Thread(open.thread);
        if here {
            // What did not come is asked for again.
            pictures::again(ctx);
            open.shapes = pictures::sizes(ctx);
            if open.before.is_some() {
                self.prompts(open.thread);
            }
            self.store.open(*open);
            self.timeline.reopened();
            self.plans();
            self.ask_apps();
        }
        here
    }

    pub(super) fn taken_back(
        &mut self,
        ctx: &Context,
        open: Box<Conversation>,
        prompt: Prompt,
        files: Vec<Attachment>,
    ) {
        let shown = Shown::Thread(open.thread);
        self.opened(ctx, open);
        self.give_back(ctx, shown, prompt, files);
    }

    /// The prompt that left the box takes the place of the one that went.
    pub(super) fn replaced(
        &mut self,
        ctx: &Context,
        thread: ThreadId,
        message: MessageId,
        prompt: Queued,
        answer: Result<Box<Conversation>, (bool, String)>,
    ) {
        let written = self.composer.drafts.of(Shown::Thread(thread));
        match answer {
            Ok(open) => {
                written.replaced(prompt);
                if self.opened(ctx, open) {
                    self.timeline.go_to_end();
                }
            }
            Err((is_gone, reason)) => {
                written.not_replaced((!is_gone).then_some(message), prompt);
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
        if !self.composer.drafts.of(shown).points.all().is_empty() {
            return self.store.problems.say(self.words.say(NOT_ASIDE));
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
    pub(super) fn give_back(&mut self, ctx: &Context, shown: Shown, (prompt, points): Prompt, files: Vec<Attachment>) {
        self.composer.drafts.of(shown).restores(&prompt, points::given(&points));
        let files = files.into_iter().map(|file| Given::Sent(Box::new(file))).collect();
        self.composer.attach(ctx, &self.link, shown, files);
    }

    pub(super) fn prepend(&mut self, thread: ThreadId, asked: MessageId, older: Result<Older, Option<String>>) {
        // The conversation was left, or read again since, or this was asked for twice.
        if self.store.open.as_ref().is_none_or(|open| open.thread != thread || open.before != Some(asked)) {
            return;
        }
        let older = match older {
            Ok(older) => older,
            Err(why) => {
                self.timeline.miss();
                return why.into_iter().for_each(|why| self.store.problems.say(why));
            }
        };
        self.timeline.shifted(older.messages.len());
        self.store.said(thread, Said::Older(older));
        self.plans();
    }

    /// The answer goes away, and its prompt is sent once more.
    pub(super) fn again(&mut self, ctx: &Context, open: Box<Conversation>, prompt: Prompt, files: Vec<Attachment>) {
        back::again(&self.link, open.thread, prompt, files);
        if self.opened(ctx, open) {
            self.timeline.go_to_end();
        }
    }
}
