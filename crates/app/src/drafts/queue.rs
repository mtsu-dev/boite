//! What waits in a box for its conversation to be free, when the core and the person both changed it.

use super::written::{Sent, Written, failure};
use api::composer::Queued;
use std::mem;

pub(super) fn ids(queued: &[Queued]) -> Vec<&str> {
    queued.iter().map(|item| &*item.id).collect()
}

pub(super) fn failed(queued: &[Queued]) -> bool {
    queued.iter().any(|item| failure(item).is_some())
}

impl Written {
    /// What waits now, with what the person did here to what waited before. `own` is what this window sent, if that is
    /// what comes back as this `revision`.
    pub(super) fn waiting(
        &self,
        was: &[Queued],
        (now, revision): (&[Queued], u64),
        own: Option<&[Queued]>,
    ) -> Vec<Queued> {
        let has = |list: &[Queued], item: &Queued| list.iter().any(|one| one.id == item.id);
        // The person may have taken one back before the core had it.
        let is_wanted = |item: &&Queued| !self.withdrawn.contains(&item.id) && !self.dropped.contains(&item.id);
        // One that was in the box as that left, and was put here again since: the core has yet to hear of it.
        let again = |item: &Queued| own.is_some_and(|sent| ids(sent) == ids(now) && !has(sent, item));
        if !self.queued.iter().any(again) && ids(&self.queued) == ids(was) && failed(&self.queued) == failed(was) {
            return now.iter().filter(is_wanted).cloned().collect();
        }
        // Those that left were sent, but for one put back here that the core never had. The new ones are after.
        // What went from here to be this very one was refused when another device wrote it.
        let gone = |item: &Queued| {
            let may_be = |sent: &&Sent| own.is_some() || sent.revision + 1 < revision;
            self.puts().filter(may_be).any(|sent| has(&sent.input.queued, item))
        };
        let stays = |item: &&Queued| has(now, item) || again(item) || !has(was, item) && !gone(item);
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
