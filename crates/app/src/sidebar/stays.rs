//! What keeps its place while a person uses the window: a click on a conversation opens it, and moves nothing in the
//! list. What has no reason to be in view any more is folded once nobody uses the window.

use super::{Sidebar, mochis::Mochis};
use crate::{
    app::{Reached, Seat, Shown, View},
    order::{Card, Part},
    store::Store,
};
use api::{MochiId, ProjectId, ThreadId};
use egui::{Context, Event, Ui};
use std::{
    collections::{HashMap, HashSet},
    mem,
};

/// How long nobody does anything before the list is put in order, in seconds.
const UNUSED: f64 = 300.0;
/// How long what a click in the list opens can take to come on screen.
const OPENS: f64 = 1.0;

#[derive(Default)]
pub(super) struct Stays {
    /// What was on screen in the last frame, and its project.
    last: Option<(Seat, Shown, Option<ProjectId>)>,
    /// The projects that are cards of the list. They stay cards when nothing goes on there any more.
    pub projects: HashSet<(Seat, ProjectId)>,
    /// The conversations that were on screen, which are not folded for being at work or at rest.
    pub rows: HashSet<(Seat, ThreadId)>,
    /// The projects where how many are at work has its own line, as others there needed the person.
    pub lines: HashSet<(Seat, ProjectId)>,
    /// The mochis whose conversation was on screen: their cards are open.
    pub mochis: HashSet<(Seat, MochiId)>,
    /// How many replies these had to read when their conversation came on screen: the card keeps the room of that.
    pub replies: HashMap<(Seat, MochiId), u32>,
    /// A narrow list has the line of the mochis that need the person, as some did.
    pub ways: bool,
    /// When a person last did something, and whether nobody did for so long that the list is to be put in order.
    used: f64,
    due: bool,
    /// When the list was last clicked, until what that opens is on screen.
    clicked: Option<f64>,
    /// Whether what is on screen was clicked where the list has it: nothing is added for it.
    pub in_place: bool,
}

impl Stays {
    fn uses(&mut self, now: f64, acts: bool) {
        let is_long = now - self.used > UNUSED;
        self.due |= is_long;
        if acts || is_long {
            self.used = now;
        }
    }

    /// Whether what comes on screen now was clicked in the list. One click opens one.
    fn is_clicked(&mut self, now: f64) -> bool {
        self.clicked.take().is_some_and(|at| now - at < OPENS)
    }
}

/// Whether a person does this, and not the system.
fn is_hand(event: &Event) -> bool {
    matches!(
        event,
        Event::PointerMoved(_)
            | Event::PointerButton { .. }
            | Event::MouseWheel { .. }
            | Event::Touch { .. }
            | Event::Key { .. }
            | Event::Text(_)
    )
}

/// The mochi whose own conversation is on screen, and how many replies it had to read.
fn own(view: &View) -> Option<((Seat, MochiId), u32)> {
    let thread = view.shown.thread()?;
    let mochi = view.store.mochis.iter().find(|mochi| mochi.thread == Some(thread))?;
    Some(((view.seat, mochi.id), mochi.unread))
}

impl Sidebar {
    /// What a person does counts, whether the list is drawn or not.
    pub fn uses(&mut self, ctx: &Context) {
        let (now, acts) = ctx.input(|input| (input.time, input.events.iter().any(is_hand)));
        self.stays.uses(now, acts);
    }

    /// Before the list is made again: what comes on screen stays where it is, and so does what was there before it.
    /// `held` is whether the pointer is over the list, or over a menu of it.
    pub(super) fn stays(&mut self, ui: &Ui, view: &View, held: bool) {
        let is_key = |event: &Event| matches!(event, Event::Key { pressed: true, .. });
        let (now, clicks, keys) =
            ui.input(|input| (input.time, input.pointer.any_click(), input.events.iter().any(is_key)));
        if clicks || keys {
            self.stays.clicked = (clicks && held).then_some(now);
        }
        let chosen = (self.display(), self.only(view));
        let is_other = self.made.is_some_and(|made| (made.1, made.2) != chosen);
        // What a person chooses to see is shown at once. Under the pointer the list stays as it was, however long it rests
        // there.
        if mem::take(&mut self.stays.due) && !held || is_other {
            let open = view.shown.thread().map(|thread| (view.seat, thread));
            let hands = open.into_iter().flat_map(|open| self.mochis.with(open));
            let mochis = hands.filter(|mochi| self.stays.mochis.contains(mochi)).collect();
            let (used, clicked) = (self.stays.used, self.stays.clicked);
            (self.stays, self.made) = (Stays { used, clicked, mochis, ..Stays::default() }, None);
            self.mochis.forgets_seen();
        }
        let last = (view.seat, view.shown, view.store.here);
        let before = self.stays.last.replace(last);
        if before == Some(last) {
            return;
        }
        let (own, thread) = (own(view), view.shown.thread());
        let is_listed = thread.is_some_and(|thread| self.rows(view).contains(&(view.seat, thread)));
        if before.map(|(seat, shown, _)| (seat, shown)) != Some((view.seat, view.shown)) {
            let is_clicked = self.stays.is_clicked(now);
            let is_in_view = || is_listed || own.is_some() || thread.is_some_and(|thread| self.has_line(view, thread));
            let in_place = is_clicked && is_in_view();
            self.stays.in_place = in_place;
        }
        let in_place = self.stays.in_place;
        if let Some(project) = view.store.here {
            let is_it = |card: &&Card| card.seat == view.seat && card.project == Some(project);
            // One at rest wakes only where its part of the list is folded, and would not show it.
            let is_folded = |card: &Card| !self.open.contains(&card.part.unwrap_or(Part::Idle));
            let wakes = || self.listing.idle.iter().find(is_it).is_none_or(is_folded);
            let is_card = || self.listing.cards.iter().any(|card| is_it(&card));
            if in_place && is_card() || !in_place && wakes() {
                self.stays.projects.insert((view.seat, project));
            }
            // Those that need the person are fewer once it is read.
            let card = self.listing.cards.iter().find(is_it);
            let counts = card.zip(view.store.project(project)).map(|(card, project)| self.counts(project, card));
            if counts.is_some_and(|counts| counts.needs() > 0 && counts.working > 0) {
                self.stays.lines.insert((view.seat, project));
            }
        }
        self.stays.rows.extend(thread.filter(|_| is_listed || !in_place).map(|thread| (view.seat, thread)));
        if let Some((mochi, replies)) = own {
            self.stays.mochis.insert(mochi);
            self.stays.replies.extend((replies > 0).then_some((mochi, replies)));
        }
    }

    /// Whether it is under a mochi, or one of the subagents under a row.
    fn has_line(&self, view: &View, thread: ThreadId) -> bool {
        self.has_under((view.seat, thread)) || self.listing.crews.values().flatten().any(|row| row.thread == thread)
    }

    /// A person folded a part of this card, or opened it. What stayed in view there is folded with it, but for what is
    /// on screen.
    pub(super) fn folds(&mut self, card: &Card, is_open: bool) {
        let shown = self.stays.last.and_then(|(seat, shown, _)| Some((seat, shown.thread()?)));
        // It shows at once, under the pointer too.
        if let Some(project) = card.project {
            self.before.remove(&(card.seat, project));
        }
        if !is_open {
            card.rows.iter().map(|row| (row.seat, row.thread)).filter(|row| Some(*row) != shown).for_each(|row| {
                self.stays.rows.remove(&row);
            });
        }
    }

    /// The same for the mochis at rest. One that has something in hand is never folded.
    pub(super) fn folds_mochis(&mut self, view: &View, mochis: &Mochis) {
        let own = own(view).map(|(own, _)| own);
        self.stays.mochis.retain(|mochi| Some(*mochi) == own || mochis.has_desk(mochi));
    }

    /// Once the list is made: the projects that are cards in it stay cards. They all are until a machine has said its
    /// conversations. Those that are cards as nothing else is are not kept while a machine is to say what it has.
    pub(super) fn keep_cards(&mut self, view: &View) {
        let is_awaited = |(seat, store): (Seat, &Store)| {
            !store.heard[2] && matches!(view.machines.reached(seat), Reached::Ready | Reached::Connecting)
        };
        let waits = self.listing.woken && self.machines(view).into_iter().any(is_awaited);
        let heard = |card: &&Card| !waits && view.machines.store(card.seat).is_some_and(|store| store.heard[2]);
        let known = |card: &Card| Some((card.seat, card.project?));
        let cards = self.listing.cards.iter().filter(heard).filter_map(known);
        self.stays.projects.extend(cards);
        // One at rest that is in view stays there. One that is not waits for the pointer to go, to be a card.
        let part = |card: &Card| if card.rows.is_empty() { Part::Bare } else { Part::Idle };
        let idle = self.listing.idle.iter().filter(|card| self.open.contains(&part(card)));
        idle.filter_map(known).for_each(|project| {
            self.stays.projects.remove(&project);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_put_in_order_once_nobody_used_it_for_long() {
        let mut stays = Stays::default();
        let mut due = |now, acts| {
            stays.uses(now, acts);
            mem::take(&mut stays.due)
        };
        assert!(!due(10.0, true));
        assert!(!due(UNUSED, false));
        assert!(due(UNUSED + 11.0, false));
        // Once, and not at every frame from there.
        assert!(!due(UNUSED + 12.0, false));
        // Who comes back finds it in order.
        assert!(due(UNUSED * 2.0 + 13.0, true));
        assert!(!due(UNUSED * 2.0 + 14.0, true));
        // Where the list is not drawn, it waits to be.
        stays.uses(UNUSED * 3.0 + 15.0, false);
        stays.uses(UNUSED * 3.0 + 16.0, true);
        assert!(stays.due);
    }

    #[test]
    fn a_click_opens_one_conversation() {
        let mut stays = Stays { clicked: Some(10.0), ..Stays::default() };
        assert!(stays.is_clicked(10.1));
        assert!(!stays.is_clicked(10.2), "the keyboard went to the next one");
        stays.clicked = Some(10.0);
        assert!(!stays.is_clicked(10.0 + OPENS));
    }
}
