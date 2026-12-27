//! The list while the pointer is over it.

use super::{Card, Listing, Row};
use api::ProjectId;

impl Listing {
    /// The same news in the places of `before`: a row does not move from under the pointer. What is new comes last.
    pub fn held(mut self, before: &Self) -> Self {
        let cards = |list: &Self| list.cards.iter().chain(&list.idle).map(|card| card.project).collect::<Vec<_>>();
        let places = cards(before);
        let place = |id: &Option<ProjectId>| places.iter().position(|known| known == id).unwrap_or(places.len());
        // A project that comes to rest waits for the pointer to go before it is folded, and one that wakes to leave.
        let was = |list: &[Card], card: &Card| list.iter().any(|known| known.project == card.project);
        let rests: Vec<_> = self.idle.extract_if(.., |card| was(&before.cards, card)).collect();
        let wakes: Vec<_> = self.cards.extract_if(.., |card| was(&before.idle, card)).collect();
        self.cards.extend(rests);
        self.idle.extend(wakes);
        for (cards, old) in
            [(&mut self.cards, &before.cards), (&mut self.idle, &before.idle), (&mut self.parts, &before.parts)]
        {
            cards.sort_by_key(|card| place(&card.project));
            for card in cards {
                let same = |known: &&Card| (known.project, known.part) == (card.project, card.part);
                let Some(known) = old.iter().find(same) else { continue };
                for (rows, old) in [
                    (&mut card.rows, &known.rows),
                    (&mut card.done, &known.done),
                    (&mut card.archived, &known.archived),
                ] {
                    let place = |row: &Row| old.iter().position(|old| old.thread == row.thread);
                    rows.sort_by_key(|row| place(row).unwrap_or(old.len()));
                }
            }
        }
        self
    }
}
