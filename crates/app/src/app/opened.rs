//! What becomes of the conversation on screen, and of its box, when the core answers about it.

use super::{App, Shown};
use crate::{
    back::{self, Prompt},
    composer::put_caret,
    conversation::NotOpened,
    files::Given,
    pictures,
    store::{Conversation, News, Older, Said},
    texts::Text,
    undo::Offer,
    web::points,
};
use api::{
    MessageId, ThreadId,
    composer::Queued,
    messages::Attachment,
    threads::{Get, GetParams},
};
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

    /// What is on screen stays there, with why it was not read again beside it.
    pub(super) fn not_opened(&mut self, thread: ThreadId, why: NotOpened) {
        if self.shown != Shown::Thread(thread) {
            return;
        }
        if self.store.open.is_some() {
            return self.store.problems.say(why.said(self.words));
        }
        // The other machines say what they have, but for what was put away there.
        for link in self.beside().filter(|_| why.is_gone()) {
            let params = GetParams { limit: Some(1), ..GetParams::page(thread) };
            link.try_ask::<Get>(params, move |answer| answer.map_or(News::Done, |_| News::Elsewhere(thread)));
        }
        self.timeline.refused = Some((thread, why));
    }

    /// This machine has the conversation that the one in front did not find.
    pub(super) fn found_here(&mut self, thread: ThreadId) {
        let is_missed = self.timeline.refused.as_ref().is_some_and(|(refused, _)| *refused == thread);
        if is_missed && self.on_screen() == Shown::Thread(thread) {
            self.visit(Shown::Thread(thread));
        }
    }

    /// Asks for it once more, or goes where it is known to be by now.
    pub(super) fn reopen(&mut self, thread: ThreadId) {
        let to = Shown::Thread(thread);
        let seat = self.holder(to);
        if seat == self.hub.seat { self.open(thread, None) } else { self.head(seat, to) }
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
                let id = prompt.id.clone();
                written.replaced(prompt);
                if self.opened(ctx, open) {
                    let open = self.store.open.as_ref();
                    self.timeline.sends(open);
                    let last = open.and_then(|open| open.messages.last()).map(|last| last.head.id);
                    self.composer.drafts.of(Shown::Thread(thread)).goes(id, last);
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
            self.timeline.sends(self.store.open.as_ref());
        }
    }
}
