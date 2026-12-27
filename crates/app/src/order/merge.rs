//! The lists of several machines as one, in the order that each of them has.

use super::{Card, Display, Listing, Part, Row, shelved, spoken};
use crate::{app::Seat, store::Store};
use api::{Time, projects::Category};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// The categories of these machines, one for each name: that of the first machine that has it.
pub fn categories<'a>(stores: impl Iterator<Item = &'a Store>) -> Vec<&'a Category> {
    let mut all = Vec::<&Category>::new();
    for store in stores {
        let new: Vec<_> = store.categories.iter().filter(|one| !all.iter().any(|other| is_same(other, one))).collect();
        all.extend(new);
    }
    all
}

/// Whether two machines mean the same one.
pub fn is_same(one: &Category, other: &Category) -> bool {
    one.id == other.id || one.name.trim().to_lowercase() == other.name.trim().to_lowercase()
}

impl Row {
    /// It works, or waits, on this machine.
    fn sit(&mut self, seat: Seat, mixed: bool) {
        (self.seat, self.mixed) = (seat, mixed);
    }
}

impl Listing {
    /// What the list shows of these machines.
    pub fn of_all(machines: &[(Seat, &Store)], display: Display) -> Self {
        let mut all = Self::default();
        for (seat, store) in machines {
            let mut one = Self::of(store, display);
            if machines.len() == 1 && *seat == Seat::default() {
                return one.wake();
            }
            one.sit(*seat, display.recent && machines.len() > 1);
            all.join(one);
        }
        // What stays in view is decided once for all: a machine where nothing goes on may stand beside a busy one.
        let mut all = all.wake();
        if machines.len() > 1 {
            all.mix(machines);
        }
        all
    }

    fn sit(&mut self, seat: Seat, mixed: bool) {
        for card in self.cards.iter_mut().chain(&mut self.idle).chain(&mut self.parts) {
            card.seat = seat;
            let rows = card.rows.iter_mut().chain(&mut card.done).chain(&mut card.archived);
            rows.for_each(|row| row.sit(seat, mixed));
        }
        self.crews.values_mut().flatten().for_each(|row| row.sit(seat, false));
        self.shelf.iter_mut().for_each(|(of, _)| *of = seat);
    }

    /// Puts another list after this one. What is no project is there once.
    fn join(&mut self, other: Self) {
        for (cards, more) in
            [(&mut self.cards, other.cards), (&mut self.idle, other.idle), (&mut self.parts, other.parts)]
        {
            for card in more {
                let same = cards
                    .iter_mut()
                    .find(|known| known.project.is_none() && card.project.is_none() && known.part == card.part);
                match same {
                    Some(known) => known.rows.extend(card.rows),
                    None => cards.push(card),
                }
            }
        }
        self.shelf.extend(other.shelf);
        self.crews.extend(other.crews);
    }

    /// The order of one list for what came from several.
    fn mix(&mut self, machines: &[(Seat, &Store)]) {
        let store = |seat: Seat| machines.iter().find(|(other, _)| *other == seat).map(|(_, store)| *store);
        let thread = |row: &Row| store(row.seat)?.thread(row.thread);
        self.cards.sort_by_key(|card| Reverse(card.last));
        self.idle.sort_by_key(|card| Reverse(card.last));
        for card in self.cards.iter_mut().chain(&mut self.parts).filter(|card| card.project.is_none()) {
            match card.part {
                Some(Part::Asleep) => card.rows.sort_by_key(|row| thread(row).and_then(|thread| thread.snoozed_until)),
                Some(Part::Archived) => {
                    card.rows.sort_by_key(|row| Reverse(thread(row).and_then(|thread| thread.archived_at)));
                }
                _ => card.rows.sort_by_cached_key(|row| {
                    thread(row).map(|thread| (thread.archived, !thread.pinned, Reverse(spoken(thread))))
                }),
            }
        }
        self.shelf.sort_by_key(|(seat, project)| {
            Reverse(store(*seat).and_then(|store| store.project(*project)).map_or(Time::default(), shelved))
        });
        self.twins(|card| Some(&*store(card.seat)?.project(card.project?)?.name));
        let known = categories(machines.iter().map(|(_, store)| *store));
        for card in self.cards.iter_mut().filter(|card| card.category.is_some()) {
            let own = store(card.seat).into_iter().flat_map(|store| &store.categories);
            let own = own.into_iter().find(|own| Some(&own.id) == card.category.as_ref());
            let first = own.and_then(|own| known.iter().find(|one| is_same(one, own)));
            card.category = first.map(|first| first.id.clone());
        }
    }

    /// Marks the projects of different machines that have the same name.
    fn twins<'a>(&mut self, name: impl Fn(&Card) -> Option<&'a str>) {
        let (mut first, mut twins) = (HashMap::new(), HashSet::new());
        let cards = || self.cards.iter().chain(&self.idle);
        for (card, name) in cards().filter_map(|card| Some((card, name(card)?))) {
            if *first.entry(name).or_insert(card.seat) != card.seat {
                twins.insert(name);
            }
        }
        let marked = self.cards.iter_mut().chain(&mut self.idle);
        marked.for_each(|card| card.twin = name(card).is_some_and(|name| twins.contains(name)));
    }
}
