//! What waits in a box for its conversation to be free: what the person does with it, and what is left when the core
//! changed it too.

use super::written::{Written, failure};
use crate::{waiting::Wish, web::points};
use api::composer::{Input, Queued};
use std::mem;

pub(super) fn ids(queued: &[Queued]) -> Vec<&str> {
    queued.iter().map(|item| &*item.id).collect()
}

pub(super) fn failed(queued: &[Queued]) -> bool {
    queued.iter().any(|item| failure(item).is_some())
}

impl Written {
    /// The core may not have done what went to it last: what was to go at once still is, before what is since.
    pub(super) fn insists(&mut self) {
        let before = self.sent.as_mut().and_then(|sent| sent.now.take());
        let waits = |id: &String| self.queued.iter().chain(&self.leaving).any(|item| item.id == *id);
        self.now = before.filter(waits).or(self.now.take());
    }

    /// Has the core send this once the conversation is free, or in the place of what runs.
    pub fn send(&mut self, item: Queued, now: bool) {
        if now {
            self.now = Some(item.id.clone());
        }
        self.leaving.push(item);
        self.due = Some(0.0);
    }

    /// The same for one that was to have its conversation first: it may be held here, and is then from before what waits.
    pub fn send_held(&mut self, item: Queued) {
        match self.freed(&item.id) {
            Some(item) => self.leaving.insert(0, item),
            None => self.leaving.push(item),
        }
        self.due = Some(0.0);
    }

    /// Those that the core may take for deleted by another device, should it have had them. With something in its box it
    /// is not told: that may be one that the other device took back to change it, whose words left the box here.
    pub(super) fn unheard_of(&self) -> Vec<String> {
        let is_bare = |input: &Input| {
            input.text.trim().is_empty() && input.attachments.is_empty() && points::read(&input.more).is_empty()
        };
        let new = self.leaving.iter().filter(|item| !self.resent.contains(&item.id));
        new.filter(|_| self.input().is_none_or(is_bare)).map(|item| item.id.clone()).collect()
    }

    /// The last of those that wait, for the core or for the conversation, and that can be taken back.
    pub fn last(&self) -> Option<&Queued> {
        self.leaving.iter().rfind(|item| !self.is_put(&item.id)).or(self.queued.last())
    }

    /// Whether some wait, those on their way to the core included.
    pub fn has_some_waiting(&self) -> bool {
        !self.leaving.is_empty() || !self.queued.is_empty()
    }

    pub(super) fn drop(&mut self, id: &str) {
        // It says so again when it forgot what it had, and is given what went before that.
        let had = self.queued.extract_if(.., |item| item.id == id).count() > 0;
        let gone = self.unsend(id);
        if had || gone.is_some() {
            self.dropped.push(id.into());
        }
        // Another one that waits may have the same file: that one keeps its own.
        for named in gone.map_or_else(Vec::new, |item| item.attachments) {
            let at = self.owed.iter().position(|file| file.stands_for(&named.asset_id));
            at.into_iter().for_each(|at| drop(self.owed.remove(at)));
        }
        self.due = Some(0.0);
    }

    /// Takes out one that has not left, unless it is on its way. The core may say yet that it had it before it went away.
    fn unsend(&mut self, id: &str) -> Option<Queued> {
        let at = self.leaving.iter().position(|item| item.id == id).filter(|_| !self.is_put(id))?;
        Some(self.leaving.remove(at))
    }

    /// Whether this one is on its way to the core.
    fn is_put(&self, id: &str) -> bool {
        self.sent.iter().flat_map(|sent| &sent.input.queued).any(|item| item.id == id)
    }

    /// The same for one that goes on in the box.
    pub(super) fn withdraws(&mut self, id: &str) -> Option<Queued> {
        let item = self.unsend(id)?;
        self.withdrawn.push(id.into());
        Some(item)
    }

    /// Puts one that waits in the place of another.
    fn move_to(&mut self, id: &str, place: usize) {
        if let Some(at) = self.queued.iter().position(|item| item.id == id) {
            let item = self.queued.remove(at);
            self.queued.insert(place.min(self.queued.len()), item);
            self.due = Some(0.0);
        }
    }

    /// One that failed holds the others: the person wants them to go now.
    fn go_on(&mut self) {
        self.queued.iter_mut().filter_map(|item| item.request.as_mut()).for_each(|request| request.failed = None);
        self.due = Some(0.0);
    }

    /// Does what the person wants of one that waits.
    pub fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::Change(id) => self.take_back(&id),
            Wish::Before(id, place) => self.move_to(&id, place),
            Wish::Drop(id) => self.drop(&id),
            Wish::Again => self.go_on(),
            Wish::Now => {
                self.now = self.queued.first().map(|item| item.id.clone());
                self.due = Some(0.0);
            }
        }
    }

    /// What waits now, with what the person did here to what waited before.
    pub(super) fn waiting(&self, was: &[Queued], now: &[Queued]) -> Vec<Queued> {
        let has = |list: &[Queued], item: &Queued| list.iter().any(|one| one.id == item.id);
        // The person may have taken one back before the core had it.
        let is_wanted = |item: &&Queued| !self.withdrawn.contains(&item.id) && !self.dropped.contains(&item.id);
        // One that was in the box as something left, and was put here again since: the core may have yet to hear of it.
        let again = |item: &Queued| self.puts().any(|sent| !has(&sent.input.queued, item));
        if !self.queued.iter().any(again) && ids(&self.queued) == ids(was) && failed(&self.queued) == failed(was) {
            return now.iter().filter(is_wanted).cloned().collect();
        }
        // Those that left were sent, but for one put back here that the core never had. The new ones are after. Nobody
        // knows what became of one that went from here: it stays until the core says so, which drops one that it sent.
        let stays = |item: &&Queued| has(now, item) || again(item) || !has(was, item);
        let here = self.queued.iter().filter(stays);
        let new = now.iter().filter(|item| !has(was, item) && !has(&self.queued, item)).filter(is_wanted);
        here.chain(new).cloned().collect()
    }

    /// Those that were taken back, and wait again: they did not when the core last said so, nor in what went from here.
    pub(super) fn anew(&self, was: &[Queued], now: &[Queued]) -> Vec<String> {
        let has = |list: &[Queued], id: &String| list.iter().any(|item| item.id == *id);
        let is_anew =
            |id: &&String| has(now, id) && !has(was, id) && !self.puts().any(|sent| has(&sent.input.queued, id));
        self.withdrawn.iter().filter(is_anew).cloned().collect()
    }

    /// What was taken back here may only be in what waits: some of what is in the box left it elsewhere, or it waits
    /// `anew`.
    pub(super) fn waits_after_all(
        &mut self,
        now: &[Queued],
        queued: &mut Vec<Queued>,
        is_it: impl Fn(&String) -> bool,
    ) {
        let (gone, stays): (Vec<_>, Vec<_>) = mem::take(&mut self.withdrawn)
            .into_iter()
            .partition(|id| is_it(id) && now.iter().any(|item| item.id == *id));
        self.withdrawn = stays;
        if gone.is_empty() {
            return;
        }
        queued.extend(now.iter().filter(|item| gone.contains(&item.id)).cloned());
        queued.sort_by_key(|item| now.iter().position(|one| one.id == item.id).unwrap_or(usize::MAX));
    }
}
