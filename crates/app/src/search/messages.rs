//! Where the words were said, on every machine that answers. One that does not is named, and the others stand.

use super::{Heard, names};
use crate::{
    app::{Order, Reached, Seat, View},
    ask::Ask,
    order::State,
    palette::Line,
    store::News,
    texts::Text,
};
use api::{
    rules::Whole,
    search::{Found, Match, Search, SearchParams},
};

const PASSAGE: Text = Text("Open passage", "Ouvrir le passage");
const MENTIONS: Text = Text("Mentions in messages", "Mentions dans les messages");
const NOT_SEARCHED: Text =
    Text("Messages and attachments not searched on {}.", "Messages et pièces jointes non recherchés sur {}.");
/// How many are asked of each machine, and shown of all.
const MOST: Whole<1, 50> = Whole(20);

/// How far a machine is with it.
enum Stands {
    Looks,
    Failed,
    Found,
}

#[derive(Default)]
pub struct Messages {
    asked: Vec<(Seat, Stands)>,
    /// Those of all the machines, the best first.
    found: Vec<(Seat, Match)>,
}

impl Messages {
    /// Asks each machine that answers, once.
    pub fn ask(&mut self, view: &View, written: &str, orders: &mut Vec<Order>) {
        if written.is_empty() {
            return;
        }
        for (seat, store) in view.machines.stores() {
            let known = self.asked.iter().position(|(other, _)| *other == seat);
            match known {
                // It is asked again once it is back. What it found is still true.
                Some(at) if !store.connected => drop(self.asked.remove(at)),
                None if store.connected => {
                    self.asked.push((seat, Stands::Looks));
                    let params =
                        SearchParams { query: written.into(), limit: Some(MOST), include_archived: Some(true) };
                    let query = written.to_string();
                    let ask =
                        Ask::of::<Search>(params, move |found| News::Found(Heard::Messages(query.clone(), found.ok())));
                    orders.push(if seat == view.seat { Order::Ask(ask) } else { Order::Ask(ask).on(seat) });
                }
                _ => {}
            }
        }
    }

    pub fn hear(&mut self, seat: Seat, found: Option<Found>) {
        if let Some((_, stands)) = self.asked.iter_mut().find(|(other, _)| *other == seat) {
            *stands = if found.is_some() { Stands::Found } else { Stands::Failed };
        }
        let Some(found) = found else { return };
        self.found.retain(|(other, _)| *other != seat);
        self.found.extend(found.matches.into_iter().map(|one| (seat, one)));
        self.found.sort_by(|(_, one), (_, other)| {
            let time = other.message_created_at.0.cmp(&one.message_created_at.0);
            other.score.total_cmp(&one.score).then(time)
        });
    }

    /// Asks those that failed once more.
    pub fn again(&mut self) {
        self.asked.retain(|(_, stands)| !matches!(stands, Stands::Failed));
    }

    /// The machines where nothing was looked for, and whether one of them can be asked again.
    pub fn missed(&self, view: &View) -> Option<(String, bool)> {
        let failed = |seat| self.asked.iter().any(|(other, at)| *other == seat && matches!(at, Stands::Failed));
        let all = view.machines;
        let out = all.all().into_iter().map(|(seat, _)| seat).filter(|seat| {
            let is_away = !matches!(all.reached(*seat), Reached::Ready | Reached::Connecting);
            is_away || failed(*seat)
        });
        let names: Vec<_> = out.map(|seat| all.name(seat)).collect();
        let again = self.asked.iter().any(|(_, at)| matches!(at, Stands::Failed));
        (!names.is_empty()).then(|| (view.set.words.fill(NOT_SEARCHED, names.join(", ")), again))
    }

    pub fn lines<'a>(&self, view: &View<'a>) -> impl Iterator<Item = Line<'a>> {
        let line = |(seat, found): &(Seat, Match)| said(&view.at(*seat)?, found);
        self.found.iter().filter_map(line).take(MOST.0 as usize)
    }
}

/// A place where the words were said.
fn said<'a>(view: &View<'a>, found: &Match) -> Option<Line<'a>> {
    let words = view.set.words;
    let thread = view.store.thread(view.store.root(found.thread_id))?;
    let about = words.said_by(found.role, &found.snippet.replace('\n', " "));
    let order = Order::Read(found.thread_id, found.message_id);
    let order = if view.is_front() { order } else { order.on(view.seat) };
    Some(Line { about, order, goes: PASSAGE, ..names::line(view, thread, words.say(MENTIONS), State::Rests) })
}
