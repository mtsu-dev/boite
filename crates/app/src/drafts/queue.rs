//! What waits in a box for its conversation to be free, when the core and the person both changed it.

use super::written::{Written, failure};
use api::composer::Queued;

pub(super) fn ids(queued: &[Queued]) -> Vec<&str> {
    queued.iter().map(|item| &*item.id).collect()
}

pub(super) fn failed(queued: &[Queued]) -> bool {
    queued.iter().any(|item| failure(item).is_some())
}

impl Written {
    /// What waits now, with what the person did here to what waited before. `own` is what this window sent, if that is
    /// what comes back.
    pub(super) fn waiting(&self, was: &[Queued], now: &[Queued], own: Option<&[Queued]>) -> Vec<Queued> {
        let has = |list: &[Queued], item: &Queued| list.iter().any(|one| one.id == item.id);
        // The person may have taken one back before the core had it.
        let is_wanted = |item: &&Queued| !self.withdrawn.contains(&item.id);
        // One that was in the box as that left, and was put here again since: the core has yet to hear of it.
        let again = |item: &Queued| own.is_some_and(|sent| ids(sent) == ids(now) && !has(sent, item));
        if !self.queued.iter().any(again) && ids(&self.queued) == ids(was) && failed(&self.queued) == failed(was) {
            return now.iter().filter(is_wanted).cloned().collect();
        }
        // Those that left were sent, but for one put back here that the core never had. The new ones are after.
        let gone = |item: &Queued| self.puts().any(|sent| has(&sent.input.queued, item));
        let stays = |item: &&Queued| has(now, item) || again(item) || !has(was, item) && !gone(item);
        let here = self.queued.iter().filter(stays);
        let new = now.iter().filter(|item| !has(was, item) && !has(&self.queued, item)).filter(is_wanted);
        here.chain(new).cloned().collect()
    }
}
