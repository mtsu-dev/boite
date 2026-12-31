//! The list while the pointer is over it.

use super::{Card, Listing, Row};
use crate::app::Machines;
use api::{ProjectId, ThreadId};
use std::collections::HashMap;

impl Row {
    /// Whether both are of one conversation.
    pub fn is(&self, other: &Self) -> bool {
        (self.seat, self.thread) == (other.seat, other.thread)
    }

    /// The same one as it stands by now, unless it is no more.
    pub fn again(&self, machines: Machines, crews: &HashMap<ThreadId, Vec<Self>>) -> Option<Self> {
        let thread = machines.store(self.seat)?.thread(self.thread)?;
        let Self { seat, mixed, placed, mochi, desk, .. } = *self;
        let crew = crews.get(&self.thread).map_or(&[][..], |crew| crew);
        Some(Self { seat, mixed, placed, mochi, desk, ..Self::of(thread, crew) })
    }
}

/// Puts these in the places they had, the new ones last. `kept` stays where it was, and is nowhere else.
pub fn settle(rows: &mut Vec<Row>, old: &[Row], kept: Option<Row>) {
    // A list may have every conversation: each is looked up, and not compared with all others.
    let places: HashMap<_, _> = old.iter().enumerate().rev().map(|(at, row)| ((row.seat, row.thread), at)).collect();
    let place = |row: &Row| places.get(&(row.seat, row.thread)).copied();
    rows.sort_by_key(|row| place(row).unwrap_or(old.len()));
    let Some(kept) = kept else { return };
    match place(&kept) {
        None => rows.retain(|row| !row.is(&kept)),
        Some(at) if !rows.iter().any(|row| row.is(&kept)) => {
            let Row { mixed, placed, mochi, desk, .. } = old[at];
            rows.insert(at.min(rows.len()), Row { mixed, placed, mochi, desk, ..kept });
        }
        Some(_) => {}
    }
}

impl Listing {
    fn all(&self) -> impl Iterator<Item = &Row> {
        let cards = self.cards.iter().chain(&self.idle).chain(&self.parts);
        cards.flat_map(|card| card.rows.iter().chain(&card.done).chain(&card.archived))
    }

    /// One of the conversations of this list or of `more`, as it stands in `machines` by now.
    pub fn find<'a>(
        &'a self,
        is_it: impl Fn(&Row) -> bool,
        more: impl Iterator<Item = &'a Row>,
        (machines, crews): (Machines, &HashMap<ThreadId, Vec<Row>>),
    ) -> Option<Row> {
        let mut all = self.all().chain(self.crews.values().flatten()).chain(more);
        all.find(|row| is_it(row))?.again(machines, crews)
    }

    /// The same news in the places of `before`: a row does not move from under the pointer. What is new comes last.
    /// `kept`, that the pointer is on, does not leave its place, whatever part of the list it belongs to by now.
    pub fn held(mut self, before: &Self, kept: Option<Row>) -> Self {
        let cards = |list: &Self| list.cards.iter().chain(&list.idle).map(|card| card.project).collect::<Vec<_>>();
        let places = cards(before);
        let place = |id: &Option<ProjectId>| places.iter().position(|known| known == id).unwrap_or(places.len());
        // A project that comes to rest waits for the pointer to go before it is folded, and one that wakes to leave.
        let was = |list: &[Card], card: &Card| list.iter().any(|known| known.project == card.project);
        let rests: Vec<_> = self.idle.extract_if(.., |card| was(&before.cards, card)).collect();
        let wakes: Vec<_> = self.cards.extract_if(.., |card| was(&before.idle, card)).collect();
        self.cards.extend(rests);
        self.idle.extend(wakes);
        for (parent, old) in &before.crews {
            if kept.is_some_and(|kept| old.iter().any(|row| row.is(&kept))) {
                self.crews.entry(*parent).or_default();
            }
            if let Some(crew) = self.crews.get_mut(parent) {
                settle(crew, old, kept);
            }
        }
        let kept = kept.filter(|kept| before.all().any(|row| row.is(kept)));
        for (cards, old) in
            [(&mut self.cards, &before.cards), (&mut self.idle, &before.idle), (&mut self.parts, &before.parts)]
        {
            cards.sort_by_key(|card| place(&card.project));
            for card in cards {
                let same = |known: &&Card| (known.project, known.part) == (card.project, card.part);
                let known = old.iter().find(same);
                let of = |rows: fn(&Card) -> &Vec<Row>| known.map_or(&[][..], |known| rows(known));
                settle(&mut card.rows, of(|card| &card.rows), kept);
                settle(&mut card.done, of(|card| &card.done), kept);
                settle(&mut card.archived, of(|card| &card.archived), kept);
            }
        }
        self
    }
}
