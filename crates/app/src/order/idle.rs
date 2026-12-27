//! Which projects are folded at the foot of the list, as nothing goes on there.

use super::{Card, Display, Listing, State};
use crate::{app::Shown, store::Store};

impl Default for Display {
    fn default() -> Self {
        Self {
            recent: false,
            group_working: false,
            group_idle: true,
            done: false,
            own_order: false,
            only: None,
            categories: false,
        }
    }
}

impl Store {
    /// Remembers the project of what is on screen.
    pub fn look_at(&mut self, shown: Shown) {
        let thread = || self.thread(shown.thread()?)?.project_id;
        self.here = shown.draft().map_or_else(thread, |project| project.or(self.apart()));
    }
}

/// Whether nothing goes on there, and nothing there is for the person: no pin, nothing written, not what they look at.
fn rests(store: &Store, card: &Card) -> bool {
    let quiet = card.rows.iter().all(|row| {
        let pinned = store.thread(row.thread).is_some_and(|thread| thread.pinned);
        matches!(row.state, State::Rests) && !pinned && !store.unsent.contains(&row.thread)
    });
    let drafted = store.drafts.iter().any(|entry| entry.shown.draft().flatten().or(store.apart()) == card.project);
    quiet && !drafted && store.here != card.project
}

/// The cards of the list, then those that are folded.
pub fn part(cards: Vec<Card>, store: &Store, display: Display) -> (Vec<Card>, Vec<Card>) {
    // A project whose conversations were not heard yet is not one without any.
    if !display.group_idle || !store.heard[2] {
        return (cards, Vec::new());
    }
    cards.into_iter().partition(|card| !rests(store, card))
}

impl Listing {
    /// Those with conversations are not folded when nothing else would show.
    pub(super) fn wake(mut self) -> Self {
        if self.cards.is_empty() {
            (self.cards, self.idle) = self.idle.into_iter().partition(|card| !card.rows.is_empty());
        }
        self
    }
}
