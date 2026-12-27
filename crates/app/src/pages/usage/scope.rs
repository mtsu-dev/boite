//! What a page adds up: what each of the machines that answer said, or the one that a person chose.

use crate::{
    app::{Machines, Order, Reached, Seat},
    facts::Mark,
    form::Form,
    store::Store,
    texts::Text,
    words::Words,
};
use api::Method;
use std::collections::BTreeMap;

const MISSING: Text = Text("Not counted, not connected: {}", "Non comptées, déconnectées\u{a0}: {}");

/// What was asked of each of them, and the count there of what makes its answer an old one.
#[derive(Clone, Default)]
pub struct Asks {
    mark: Option<Mark>,
    /// Those on screen, which stay until one of the next ones comes.
    seen: Option<Mark>,
    of: BTreeMap<Seat, u64>,
}

pub struct Answers<'a, A> {
    pub of: Vec<(Seat, &'a A)>,
    pub refused: Vec<(Seat, &'a str)>,
    /// One of them has yet to say something.
    pub waits: bool,
    /// Which ones these are, and how many came: another key is another sum.
    pub key: (Option<Mark>, u64, Vec<Seat>),
}

impl Asks {
    /// Another question than the last one.
    pub fn renew(&mut self) {
        (self.mark, self.of) = (Some(Mark::next()), BTreeMap::new());
    }

    /// The same once more.
    pub fn again(&mut self) {
        self.of.clear();
    }

    /// Asks each of them once, then again when something ended there or when it is back.
    pub fn tend<'a, M: Method<Params: Clone + Sync>>(
        &mut self,
        form: &mut Form<'a>,
        seats: &[Seat],
        count: fn(&Store) -> u64,
        params: &M::Params,
    ) -> Answers<'a, M::Answer> {
        let (machines, mark) = (form.view.machines, *self.mark.get_or_insert_with(Mark::next));
        let stores: Vec<_> = seats.iter().filter_map(|seat| Some((*seat, machines.store(*seat)?))).collect();
        self.of.retain(|seat, _| seats.contains(seat));
        for (seat, store) in &stores {
            let now = count(store);
            let is_old = store.facts.to::<M>(mark).is_some() && self.of.get(seat) != Some(&now);
            if is_old || !self.of.contains_key(seat) {
                self.of.insert(*seat, now);
                form.orders.push(Order::learn_to::<M>(mark, params.clone()).on(*seat));
            }
        }
        if stores.iter().any(|(_, store)| store.facts.to::<M>(mark).is_some()) {
            self.seen = self.mark;
        }
        let mut answers =
            Answers { of: Vec::new(), refused: Vec::new(), waits: false, key: (self.seen, 0, Vec::new()) };
        for (seat, store) in stores {
            match self.seen.and_then(|mark| store.facts.to::<M>(mark)) {
                None => answers.waits = true,
                Some(Err(reason)) => answers.refused.push((seat, reason)),
                Some(Ok(answer)) => {
                    answers.key.1 += store.facts.came;
                    answers.key.2.push(seat);
                    answers.of.push((seat, answer));
                }
            }
        }
        answers
    }
}

/// Those that answer, this computer first, of all or of the one that was chosen.
pub fn ready(machines: Machines, chosen: Option<Seat>) -> Vec<Seat> {
    let all = machines.all().into_iter().map(|(seat, _)| seat);
    all.filter(|seat| chosen.is_none_or(|one| one == *seat) && machines.reached(*seat) == Reached::Ready).collect()
}

/// Which ones are not in the sum, when there are some.
pub fn missing(machines: Machines, chosen: Option<Seat>, words: &Words) -> Option<String> {
    let all = machines.all().into_iter().map(|(seat, _)| seat);
    let out = all.filter(|seat| chosen.is_none_or(|one| one == *seat) && machines.reached(*seat) != Reached::Ready);
    let out: Vec<_> = out.map(|seat| machines.name(seat)).collect();
    (machines.is_several() && !out.is_empty()).then(|| words.fill(MISSING, out.join(", ")))
}
