//! The lists of several machines as one, in the order that each of them has.

use super::{Card, Display, Listing, Part, Row, shelved, spoken};
use crate::{app::Seat, store::Store};
use api::{ProjectId, Time, projects::Category};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// The categories of these machines, one for each name: that of the first machine that has it. The first one says their
/// order, and `order` where those of the others stand among them. One that is not in it comes last.
pub fn categories<'a>(stores: impl Iterator<Item = &'a Store>, order: &[String]) -> Vec<&'a Category> {
    let mut all = Vec::<&Category>::new();
    for store in stores {
        let is_first = all.is_empty();
        for one in &store.categories {
            if !all.iter().any(|other| is_same(other, one)) {
                let at = if is_first { None } else { place(&all, order, one) };
                all.insert(at.unwrap_or(all.len()), one);
            }
        }
    }
    all
}

/// After the last of those that it comes after, or else before the first of the others.
fn place(all: &[&Category], order: &[String], one: &Category) -> Option<usize> {
    let nth = |one: &Category| order.iter().position(|name| *name == key(&one.name));
    let own = nth(one)?;
    let before = all.iter().rposition(|other| nth(other).is_some_and(|other| other < own));
    before.map(|at| at + 1).or_else(|| all.iter().position(|other| nth(other).is_some()))
}

/// The whole of an order once those that are shown changed places: the others keep theirs, and new ones come last.
pub fn slots<T: Clone + PartialEq>(whole: &[T], shown: &[T]) -> Vec<T> {
    let new = shown.iter().filter(|one| !whole.contains(one));
    let mut next = shown.iter();
    let all = whole.iter().chain(new);
    all.filter_map(|one| if shown.contains(one) { next.next() } else { Some(one) }).cloned().collect()
}

/// The name of a category as it is compared, on whatever machine it is.
pub fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Whether two machines mean the same one.
pub fn is_same(one: &Category, other: &Category) -> bool {
    key(&one.name) == key(&other.name)
}

impl Row {
    /// It works, or waits, on this machine.
    fn sit(&mut self, seat: Seat, mixed: bool) {
        (self.seat, self.mixed) = (seat, mixed);
    }
}

impl Listing {
    /// What the list shows of these machines.
    pub fn of_all(machines: &[(Seat, &Store)], display: Display, stay: &HashSet<(Seat, ProjectId)>) -> Self {
        let mut all = Self::default();
        for (seat, store) in machines {
            let stay = stay.iter().filter(|(of, _)| of == seat).map(|(_, project)| *project).collect();
            let mut one = Self::of(store, display, &stay);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AWAY, HOME};

    fn store(names: &[&str]) -> Store {
        let named = |name: &&str| Category { id: format!("{name} of {}", names.len()), name: (*name).into() };
        Store { categories: names.iter().map(named).collect(), ..Store::default() }
    }

    #[test]
    fn the_categories_of_several_machines_hold_the_order_a_person_gave() {
        let stores = [store(&["Work", "Play"]), store(&["Errands", "play ", "Later"])];
        let named = |order: &[&str]| {
            let order: Vec<_> = order.iter().map(|name| (*name).to_string()).collect();
            categories(stores.iter(), &order).into_iter().map(|one| one.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(named(&[]), ["Work", "Play", "Errands", "Later"], "the first machine leads");
        assert_eq!(named(&["errands", "work", "later", "play"]), ["Errands", "Work", "Later", "Play"]);
        assert_eq!(named(&["work", "errands"]), ["Work", "Errands", "Play", "Later"], "a new one comes last");
    }

    #[test]
    fn what_does_not_show_keeps_its_place_in_an_order() {
        assert_eq!(slots(&["a", "gone", "b", "c"], &["c", "a", "b", "new"]), ["c", "gone", "a", "b", "new"]);
        assert_eq!(slots(&[], &["b", "a"]), ["b", "a"]);
    }

    #[test]
    fn a_project_stays_a_card_on_the_machine_where_it_was_one() {
        let id = ProjectId::new();
        let project = serde_json::json!({ "id": id, "name": "Garden", "path": "/garden", "createdAt": 0 });
        // A copy of a data folder has the same projects.
        let store =
            Store { projects: vec![serde_json::from_value(project).unwrap()], heard: [true; 3], ..Store::default() };
        let display = Display { group_idle: true, ..Display::default() };
        let listing = Listing::of_all(&[(HOME, &store), (AWAY, &store)], display, &HashSet::from([(AWAY, id)]));
        let seats = |cards: &[Card]| cards.iter().map(|card| card.seat).collect::<Vec<_>>();
        assert_eq!((seats(&listing.cards), seats(&listing.idle)), (vec![AWAY], vec![HOME]));
    }
}
