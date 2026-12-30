//! What a person sends before the core said which agents it has: it waits for them, then goes by itself.

use super::{App, Order, Shown};
use crate::commands;
use api::composer::Queued;
use egui::Context;
use std::mem;

impl App {
    /// Keeps a prompt that means one thing or another by what its agent can do, while nobody knows it. Gives it back
    /// when it can go.
    pub(super) fn keep_early(&mut self, shown: Shown, prompt: Box<Queued>, now: bool) -> Option<Box<Queued>> {
        let asks = prompt.attachments.is_empty() && commands::question(&prompt.text).is_some();
        if self.store.knows_agents() || !asks {
            return Some(prompt);
        }
        self.wait_early(shown, prompt, now);
        None
    }

    /// Has it wait. The core keeps it meanwhile, for a window that closes before it goes.
    pub(super) fn wait_early(&mut self, shown: Shown, prompt: Box<Queued>, now: bool) {
        self.composer.drafts.of(shown).hold(&prompt);
        self.early.push((shown, prompt, now));
    }

    /// Does what waited, once the agents are known.
    pub(super) fn catch_up(&mut self, ctx: &Context) {
        if !self.store.knows_agents() {
            return;
        }
        for (shown, prompt, now) in mem::take(&mut self.early) {
            let prompt = self.composer.drafts.of(shown).freed(&prompt.id).map_or(prompt, Box::new);
            let own = shown.thread().and_then(|thread| commands::beside(&self.store, thread, &prompt.text));
            let order = match own.filter(|_| prompt.attachments.is_empty()) {
                None => Order::Send(shown, prompt, now),
                Some(Ok(order)) if self.shown == shown => order,
                other => {
                    self.composer.drafts.of(shown).back(*prompt);
                    let Some(Err(why)) = other else { continue };
                    Order::Say(why)
                }
            };
            self.obey(ctx, order);
        }
    }

    /// Asks again for the conversations whose answer was lost. The core makes none of them twice.
    pub(super) fn ask_again(&mut self, ctx: &Context) {
        for (shown, prompt, asked) in mem::take(&mut self.cut) {
            match asked {
                Some(asked) => self.make(shown, *prompt, *asked),
                None => self.begin(ctx, shown, *prompt),
            }
        }
    }

    /// The conversation of this prompt was not made: it is in its box again.
    pub(super) fn not_begun(&mut self, shown: Shown, prompt: Queued) {
        self.composer.drafts.ready.over(&prompt.id);
        self.composer.drafts.of(shown).not_begun(prompt);
        let here = self.composer.drafts.named(self.shown);
        if here == shown {
            return;
        }
        if self.is_private(shown) {
            // It was left, and nothing of it stays.
            return self.forget(shown);
        }
        // Who is before an empty box has the words back in it. Who is on another machine stays there.
        let is_empty = !self.is_private(here) && self.composer.drafts.is_vacant(here);
        if !self.is_beside() && is_empty && here.draft().is_some() && here.draft() == shown.draft() {
            self.visit(shown);
        }
    }

    /// The core does not say it: what was sent is in its box again. A conversation whose answer was lost is not of them: it
    /// may be there already.
    pub(super) fn give_up_early(&mut self) {
        for (shown, prompt, _) in mem::take(&mut self.early).into_iter().rev() {
            let written = self.composer.drafts.of(shown);
            let prompt = written.freed(&prompt.id).unwrap_or(*prompt);
            written.back(prompt);
        }
    }
}
