//! What a card shows of its conversations while the pointer is over the list: what it showed before, whatever ends or
//! begins meanwhile. A row that comes to the others, or leaves them, waits for the pointer to go.

use super::{Sidebar, line::is_quietly_busy};
use crate::{
    app::View,
    order::{Card, Row, State},
};
use api::ThreadId;
use egui::{Event, Ui};
use std::collections::HashSet;

/// How many conversations at rest a card shows before the others are folded.
const FIRST: usize = 3;

/// What a person chose for a card. What they change shows at once.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Chosen {
    grouped: bool,
    working: bool,
    whole: bool,
}

/// What a card showed when the pointer came over the list.
pub(super) struct Before {
    chosen: Chosen,
    known: HashSet<ThreadId>,
    /// Those at work, which are a part of their own.
    apart: HashSet<ThreadId>,
    folded: HashSet<ThreadId>,
    /// Whether a line of its own said how many are at work.
    pub working: bool,
    /// Those that were out of sight and came under the others since, as they waited on the person.
    out: Vec<ThreadId>,
}

/// How long what a person does moves the list, in seconds, and how long what they put away can take to go.
const MOMENT: f64 = 0.5;
const GOES: f64 = 3.0;

/// What a person did last: how much is folded or open, since when, and until when a button they pressed counts, or that
/// or a key for what they put away.
#[derive(Default)]
pub(super) struct Acts {
    open: [usize; 10],
    folds: f64,
    presses: f64,
    goes: f64,
}

impl Acts {
    /// Whether what goes from the list can be what a person just put away.
    pub fn goes(&self, ui: &Ui) -> bool {
        ui.input(|input| input.time) < self.goes
    }
}

/// Where each conversation of a card is.
pub(super) struct Shared<'a> {
    pub own: Vec<&'a Row>,
    /// Those beyond the line that folds them, or would: they are in `own` when all are shown.
    pub folded: Vec<&'a Row>,
    pub whole: bool,
    pub apart: Vec<&'a Row>,
}

impl Sidebar {
    /// Whether a person folded or opened something a moment ago, and whether they pressed anything.
    pub(super) fn acts(&mut self, ui: &Ui) -> (bool, bool) {
        let is_press = |event: &Event| matches!(event, Event::PointerButton { .. });
        let is_key = |event: &Event| matches!(event, Event::Key { pressed: true, .. });
        let (now, presses, keys) =
            ui.input(|input| (input.time, input.events.iter().any(is_press), input.events.iter().any(is_key)));
        let kept = &self.kept;
        let (shut, all) = (usize::from(kept.mochis_shut), usize::from(self.mochis.all));
        let mochis = kept.mochis_open.len();
        let kept = [kept.folded.len(), kept.shut.len(), kept.working.len(), shut, all, mochis];
        let open = [self.whole.len(), self.parts.len(), self.crews.len(), self.open.len()];
        let open = std::array::from_fn(|nth| kept.iter().chain(&open).copied().nth(nth).unwrap_or_default());
        if self.acts.open != open {
            (self.acts.open, self.acts.folds) = (open, now + MOMENT);
        }
        if presses {
            self.acts.presses = now + MOMENT;
        }
        if presses || keys {
            self.acts.goes = now + GOES;
        }
        (now < self.acts.folds, now < self.acts.presses)
    }

    fn chosen(&self, card: &Card) -> Chosen {
        let open = self.open(card);
        let whole = card.project.is_some_and(|project| self.whole.contains(&project));
        Chosen { grouped: open.grouped, working: open.working, whole }
    }

    /// What the card showed before the pointer came, as long as that holds.
    pub(super) fn before(&self, card: &Card) -> Option<&Before> {
        self.before.get(&(card.seat, card.project?)).filter(|before| before.chosen == self.chosen(card))
    }

    /// Before the list is made again: remembers what it showed, or forgets it once the pointer is away.
    pub(super) fn remembers(&mut self, view: &View, held: bool) {
        if !held {
            return self.before.clear();
        }
        let cards = self.listing.cards.iter().chain(&self.listing.idle);
        let new = cards.filter(|card| card.project.is_some() && self.before(card).is_none());
        let new: Vec<_> = new
            .filter_map(|card| {
                let shared = self.share(card, &view.at(card.seat)?);
                let ids = |rows: &[&Row]| rows.iter().map(|row| row.thread).collect();
                let shown = Before {
                    chosen: self.chosen(card),
                    known: card.rows.iter().map(|row| row.thread).collect(),
                    apart: ids(&shared.apart),
                    folded: ids(&shared.folded),
                    working: self.says_working(card, view),
                    out: Vec::new(),
                };
                Some(((card.seat, card.project?), shown))
            })
            .collect();
        self.before.extend(new);
    }

    /// Once the list is made: one that is out of sight and waits on the person comes under the others at once, and stays
    /// there until the pointer is away.
    pub(super) fn comes_out(&mut self) {
        let mut before = std::mem::take(&mut self.before);
        for card in self.listing.cards.iter().chain(&self.listing.idle) {
            let Some(project) = card.project else { continue };
            let Some(before) = before.get_mut(&(card.seat, project)) else { continue };
            let Chosen { working, whole, .. } = before.chosen;
            let is_out = |id: &ThreadId| !working && before.apart.contains(id) || !whole && before.folded.contains(id);
            let is_new = |row: &&Row| {
                let is_here = self.stays.rows.contains(&(row.seat, row.thread));
                row.state == State::Waits && !is_here && is_out(&row.thread) && !before.out.contains(&row.thread)
            };
            let new: Vec<_> = card.rows.iter().filter(is_new).map(|row| row.thread).collect();
            before.out.extend(new);
        }
        self.before = before;
    }

    pub(super) fn share<'a>(&self, card: &'a Card, view: &View) -> Shared<'a> {
        let (Chosen { grouped, working, whole }, before) = (self.chosen(card), self.before(card));
        // One that was on screen does not leave the list because it was sent something, or because it was left.
        let is_here = |row: &Row| self.stays.rows.contains(&(row.seat, row.thread));
        let is_apart = |row: &&Row| match before.filter(|before| before.known.contains(&row.thread)) {
            _ if !grouped || !working && is_here(row) => false,
            Some(before) => before.apart.contains(&row.thread),
            None if working => row.state.is_busy(),
            None => is_quietly_busy(view, row),
        };
        let out = before.map_or(&[][..], |before| &before.out);
        let of = |id: &ThreadId| card.rows.iter().find(|row| row.thread == *id);
        let late: Vec<_> = out.iter().filter_map(of).collect();
        let rows = card.rows.iter().filter(|row| !out.contains(&row.thread));
        let (apart, mut own): (Vec<_>, Vec<_>) = rows.partition(is_apart);
        if let Some(before) = before.filter(|_| !whole) {
            let is_folded = |row: &&Row| before.folded.contains(&row.thread) && !is_here(row);
            let (folded, mut own): (Vec<_>, Vec<_>) = own.into_iter().partition(is_folded);
            own.extend(late);
            return Shared { own, folded, whole, apart };
        }
        own.extend(late);
        // Down to the last one that is not quiet: no row is missing between two of them, and none is folded alone.
        // Where all are shown, the line that folds them is there whatever they are: a click that reads one leaves it.
        let live = |row: &&Row| {
            let pinned = || view.store.thread(row.thread).is_some_and(|thread| thread.pinned);
            row.state != State::Rests || is_here(row) || pinned()
        };
        let last = if whole { None } else { own.iter().rposition(live) };
        let first = last.map_or(FIRST, |last| FIRST.max(last + 1));
        let first = if own.len() > first + 1 { first } else { own.len() };
        let folded = if whole { own[first..].to_vec() } else { own.split_off(first) };
        Shared { own, folded, whole, apart }
    }
}
