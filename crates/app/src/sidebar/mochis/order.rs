//! Which mochis the category shows and in what order, and what each has in hand.

use super::Mochis;
use crate::{
    app::{Seat, View},
    mochis::{Mochi, hand},
    order::{Row, State, held::settle},
    store::Store,
};
use api::{
    MochiId, ThreadId,
    mochis::{Get, Origin, PullState, Watch, WatchState},
};
use egui::Key;
use std::{
    collections::{HashMap, HashSet},
    mem,
};

/// How many at rest are shown before the others are folded.
const CALM: usize = 4;
/// The one a person drags, and the order that this makes meanwhile.
pub struct Held {
    pub key: String,
    pub order: Vec<String>,
}

impl Held {
    /// Takes the place of another one once the pointer is past the middle of it.
    pub fn pass(&mut self, (other, below): (String, bool)) {
        let place = |key: &String| self.order.iter().position(|one| one == key);
        let Some((from, to)) = place(&self.key).zip(place(&other)) else { return };
        if (from < to) == below && from != to {
            let key = self.order.remove(from);
            self.order.insert(to, key);
        }
    }
}

/// Whether a kept key is that of this one. One of the app that came before says no machine.
pub fn is_of(key: &str, kept: &str) -> bool {
    key == kept || kept.starts_with('/') && key.ends_with(kept)
}

/// What a mochi is known by in what a person chose for it.
pub fn key(store: &Store, mochi: MochiId) -> String {
    format!("{}/{mochi}", store.core)
}

pub struct Entry<'a> {
    pub seat: Seat,
    pub mochi: &'a Mochi,
    pub key: String,
    pub desk: &'a [Row],
    pub zone: Zone,
    /// A person unfolded what it has in hand.
    pub open: bool,
    /// Its conversation was on screen, which keeps it in view.
    stays: bool,
    /// Whether it was in view as the pointer came over the list, which leaves it so.
    was: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Zone {
    Pinned,
    Asks,
    Works,
    Rests,
}

impl Zone {
    fn of(mochi: &Mochi) -> Self {
        match mochi.state {
            _ if mochi.pinned => Self::Pinned,
            State::Waits | State::Failed | State::Stopped => Self::Asks,
            State::Works | State::Awaits(_) | State::Queued => Self::Works,
            State::New | State::Rests => Self::Rests,
        }
    }
}

impl Mochis {
    pub fn is_dragged(&self) -> bool {
        self.held.is_some()
    }

    pub fn let_go(&mut self) {
        self.held = None;
    }

    pub fn in_hand(&self) -> impl Iterator<Item = &Row> {
        self.desks.values().flatten()
    }

    /// What each has in hand: what it started, was given or follows, until it is over. What needs the person comes first,
    /// then what is at work, each the first one first. In a list that keeps `still` each has the place it had. The one
    /// that the pointer is on, `kept`, stays there, and so does the line of a mochi when the last one that it counts is
    /// over.
    pub fn read(
        &mut self,
        view: &View,
        machines: &[(Seat, &Store)],
        crews: &HashMap<ThreadId, Vec<Row>>,
        (still, kept): (bool, Option<Row>),
    ) {
        let before = mem::take(&mut self.desks);
        for (seat, store) in machines {
            let Some(known) = store.facts.known::<Get>() else { continue };
            let mut watches: Vec<_> = known.watches.iter().filter(|watch| is_in_hand(watch)).collect();
            watches.sort_by_key(|watch| watch.created_at.unwrap_or(watch.since));
            for watch in watches {
                let at = watch.core_id.as_ref().map_or(Some(*seat), |core| view.machines.seat(core));
                let thread = at.and_then(|at| Some((at, view.machines.store(at)?.thread(watch.thread_id)?)));
                let Some((at, thread)) = thread else { continue };
                let row = Row::of(thread, crews.get(&thread.id).map_or(&[], |crew| crew));
                let (own, placed) = ((*seat, watch.agent_id), thread.project_id.is_some());
                let mochi = view.machines.store(at).and_then(|store| hand::of_all(store).get(&thread.id).copied());
                let row = Row { seat: at, mixed: true, placed, desk: Some(own), mochi, ..row };
                self.desks.entry(own).or_default().push(row);
            }
        }
        self.desks.iter_mut().for_each(|(mochi, desk)| sort(desk, self.ranks.entry(*mochi).or_default()));
        for (mochi, old) in before.into_iter().filter(|_| still) {
            let desk = self.desks.entry(mochi).or_default();
            settle(desk, &old, kept.filter(|kept| old.iter().any(|row| row.is(kept))));
            if desk.is_empty() {
                desk.extend(old.iter().filter_map(|row| row.again(view.machines, crews)));
            }
        }
    }

    /// Puts what this one has in hand in order anew, as a person unfolds it.
    pub fn sorts(&mut self, mochi: (Seat, MochiId)) {
        self.ranks.remove(&mochi);
        if let Some(desk) = self.desks.get_mut(&mochi) {
            sort(desk, self.ranks.entry(mochi).or_default());
        }
    }

    /// Leaves each among those it was with as long as the pointer is over the list.
    pub fn holds(&mut self, view: &View, held: bool) {
        if !held {
            self.zones.clear();
            self.seen.clear();
        } else if self.zones.is_empty() {
            let all = view.machines.stores().flat_map(|(seat, store)| store.mochis.iter().map(move |one| (seat, one)));
            self.zones.extend(all.map(|(seat, mochi)| ((seat, mochi.id), Zone::of(mochi))));
        }
    }

    /// Among whom it is drawn. A pin is what a person chose, and shows at once.
    fn zone(&self, seat: Seat, mochi: &Mochi) -> Zone {
        let now = Zone::of(mochi);
        let was = self.zones.get(&(seat, mochi.id)).copied();
        was.filter(|was| (*was == Zone::Pinned) == mochi.pinned).unwrap_or(now)
    }

    /// Another list was asked for: what is in view of it is seen anew.
    pub fn forgets_seen(&mut self) {
        self.seen.clear();
    }

    /// Remembers those that are in view, until the pointer is away or a person asks for the others.
    pub fn shows(&mut self, seen: impl Iterator<Item = (Seat, MochiId)>) {
        if self.seen.is_empty() {
            self.seen.extend(seen);
        }
    }

    /// The mochis that have something in hand.
    pub fn busy(&self) -> impl Iterator<Item = (Seat, MochiId)> {
        self.desks.iter().filter(|(_, desk)| !desk.is_empty()).map(|(mochi, _)| *mochi)
    }

    /// The mochis that have it in hand.
    pub fn with(&self, open: (Seat, ThreadId)) -> impl Iterator<Item = (Seat, MochiId)> {
        let has = move |desk: &[Row]| desk.iter().any(|row| (row.seat, row.thread) == open);
        self.desks.iter().filter(move |(_, desk)| has(desk)).map(|(mochi, _)| *mochi)
    }
}

/// Among which each of them is: those that need the person, those at work, the others.
pub type Ranks = HashMap<(Seat, ThreadId), u8>;

/// One that no longer needs the person, or is no more at work, keeps the place that this gave it: a click reads a
/// failure, and would send it away from where it was clicked.
fn sort(desk: &mut [Row], ranks: &mut Ranks) {
    desk.sort_by_key(|row| {
        let rank = if row.needs() { 0 } else { 1 + u8::from(!row.state.is_busy()) };
        let known = ranks.entry((row.seat, row.thread)).or_insert(rank);
        *known = rank.min(*known);
        *known
    });
}

fn is_in_hand(watch: &Watch) -> bool {
    let merged = watch.pull_request.as_ref().is_some_and(|pull| pull.state == PullState::Merged);
    watch.origin != Origin::Touched && !merged && !matches!(watch.state, WatchState::Done | WatchState::Archived)
}

/// The whole order once the one with this key went that way among those it is drawn with.
pub fn moved(order: &[String], group: &[&str], key: &str, to: Key) -> Option<Vec<String>> {
    let at = group.iter().position(|other| *other == key)?;
    let target = match to {
        Key::ArrowUp => at.checked_sub(1)?,
        Key::ArrowDown => at + 1,
        Key::Home => 0,
        _ => group.len() - 1,
    };
    let beside = group.get(target).filter(|_| target != at)?;
    let mut next: Vec<_> = order.iter().filter(|other| *other != key).cloned().collect();
    let place = next.iter().position(|other| other == beside)?;
    next.insert(place + usize::from(target > at), key.into());
    Some(next)
}

impl Mochis {
    /// Every mochi of them, in the order they are drawn. `open` are those that a person unfolded, and `stays` those whose
    /// conversation was on screen.
    pub fn entries<'a>(
        &'a self,
        stores: &[(Seat, &'a Store)],
        (order, open, stays): (&[String], &HashSet<String>, &HashSet<(Seat, MochiId)>),
    ) -> Vec<Entry<'a>> {
        let mut entries = Vec::new();
        for (seat, store) in stores {
            for mochi in &store.mochis {
                let (id, key) = ((*seat, mochi.id), key(store, mochi.id));
                let (open, stays) = (open.contains(&key), stays.contains(&id));
                let desk = self.desks.get(&id).map_or(&[][..], |desk| desk);
                let was = (self.zones.contains_key(&id) && !self.seen.is_empty()).then(|| self.seen.contains(&id));
                entries.push(Entry { seat: *seat, mochi, key, desk, zone: self.zone(*seat, mochi), open, stays, was });
            }
        }
        let order = self.held.as_ref().map_or(order, |held| &held.order);
        let place = |entry: &Entry| order.iter().position(|key| is_of(&entry.key, key)).unwrap_or(usize::MAX);
        entries.sort_by_cached_key(|entry| (entry.zone, place(entry), entry.mochi.since));
        entries
    }
}

/// Those that are shown, and how many are folded, or would be. One that has something in hand never is, nor one that
/// was opened.
pub fn drawn<'a, 'b>(entries: &'b [Entry<'a>], all: bool) -> (Vec<&'b Entry<'a>>, usize) {
    let mut calm = 0;
    let (shown, folded): (Vec<_>, Vec<_>) = entries.iter().partition(|entry| {
        let is_calm = entry.zone == Zone::Rests && entry.desk.is_empty();
        calm += usize::from(is_calm);
        entry.was.unwrap_or(!is_calm || calm <= CALM) || entry.stays
    });
    // Where all are shown, a click on one leaves the line that folds them.
    if all { (entries.iter().collect(), calm.saturating_sub(CALM)) } else { (shown, folded.len()) }
}
