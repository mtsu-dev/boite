//! What the list is made from: what the machines know, and what the person chose to see.

use super::{Sidebar, line::place, parts};
use crate::{
    app::{Seat, View},
    mochis::hand,
    order::{Card, Display, Listing, Part, Row, categories, key, slots},
    store::Store,
};
use api::ProjectId;
use egui::{InputState, Popup, Rect, Ui, Vec2};
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

/// What a listing was made from: the state of the machines, what is shown, the minute it was, and whether the pointer
/// was over it.
pub(super) type Made = (u64, Display, Option<Seat>, u64, bool);

/// All conversations of a list but those that were put off or put away.
fn known(listing: &Listing) -> Vec<Row> {
    let working = listing.parts.iter().filter(|card| card.part == Some(Part::Working));
    listing.cards.iter().chain(&listing.idle).chain(working).flat_map(|card| &card.rows).copied().collect()
}

impl Sidebar {
    /// The one machine that alone is listed, unless it is gone.
    pub(super) fn only(&self, view: &View) -> Option<Seat> {
        self.machine.filter(|seat| view.machines.store(*seat).is_some())
    }

    /// Those whose projects can be listed.
    pub(super) fn listable<'a>(&self, view: &View<'a>) -> Vec<(Seat, &'a Store)> {
        let (one, mut all) = (self.only(view), view.machines.all());
        all.retain(|(seat, _)| one.is_none_or(|one| one == *seat));
        all
    }

    /// The machines that are listed. A project that alone is listed is on one of them.
    pub(super) fn machines<'a>(&self, view: &View<'a>) -> Vec<(Seat, &'a Store)> {
        let (project, all) = (self.display().only, self.listable(view));
        let own = project.and_then(|id| all.iter().position(|(_, store)| store.project(id).is_some()));
        if let Some(own) = own { vec![all[own]] } else { all }
    }

    /// Whether everything keeps its place: the pointer is over the list, or over a menu that was opened from it. When
    /// that menu closed, the pointer has to move away first.
    fn holds(&self, ui: &Ui, area: Rect) -> bool {
        let was = self.made.is_some_and(|made| made.4);
        let rests = || {
            let away = |input: &InputState| !input.focused || !input.pointer.has_pointer();
            ui.input(|input| !away(input) && input.pointer.delta() == Vec2::ZERO)
        };
        ui.rect_contains_pointer(area) || was && (Popup::is_any_open(ui.ctx()) || rests())
    }

    /// Makes the listing again when it can have changed, or when a minute went by: ages and what was put off.
    pub(super) fn refresh<'a>(&mut self, ui: &Ui, view: &View<'a>, area: Rect) {
        let minute = ui.input(|input| (input.time / 60.0) as u64);
        let held = self.holds(ui, area);
        self.under = self.anchor.pointed().filter(|_| held);
        self.stays(ui, view, held);
        self.remembers(view, held);
        self.mochis.holds(view, held);
        // Which projects are folded also goes with what is on screen, and with what is written and not sent.
        let parts =
            |store: &Store| (store.version, store.is_told(), store.here, store.unsent.len(), store.drafts.len());
        let mut hasher = DefaultHasher::new();
        view.machines.stores().for_each(|(seat, store)| (seat, parts(store)).hash(&mut hasher));
        let version = hasher.finish();
        let from = (version, self.display(), self.only(view), minute, held);
        let same =
            |made: Made| made == from || (made.0, made.1, made.2, made.3) == (from.0, from.1, from.2, from.3) && held;
        let is_same = self.made.is_some_and(same);
        if !is_same {
            let still = held && self.made.is_some_and(|made| (made.1, made.2) == (from.1, from.2));
            let machines = self.machines(view);
            // What an earlier window folded went by the id that a category has on its machine.
            for one in view.machines.stores().flat_map(|(_, store)| &store.categories) {
                if self.kept.shut.remove(&one.id) {
                    self.kept.shut.insert(key(&one.name));
                }
            }
            let told = |all: &[(Seat, &'a Store)]| {
                all.iter().filter(|(_, store)| store.is_told()).copied().collect::<Vec<_>>()
            };
            let mut listing = Listing::of_all(&told(&machines), from.1, &self.stays.projects);
            if from.1.own_order {
                listing.sort(
                    &self.kept.order,
                    &categories(machines.iter().map(|(_, store)| *store), view.machines.categories),
                );
            }
            let kept = self.under.filter(|_| still && !self.acts.goes(ui)).and_then(|under| {
                let here = (view.machines, &listing.crews);
                self.listing.find(|row| place(row) == under, self.mochis.in_hand(), here)
            });
            self.mochis.read(view, &machines, &listing.crews, (still, kept));
            self.listing = if still { listing.held(&self.listing, kept) } else { listing };
            self.known = if from.1.only.is_some() || from.2.is_some() {
                let all = Display { only: None, ..from.1 };
                known(&Listing::of_all(&told(&view.machines.all()), all, &HashSet::new()))
            } else {
                known(&self.listing)
            };
            self.name_hands(view);
            self.keep_cards(view);
            for card in &mut self.listing.idle {
                card.part = card.rows.is_empty().then_some(Part::Bare);
            }
            self.gather(view, still);
            self.comes_out();
            if from.1.recent {
                self.listing.cards.iter_mut().for_each(|card| parts::days(card, view));
            }
        }
        self.made = Some(from);
        self.comes(ui, view, is_same);
        ui.ctx().request_repaint_after_secs(60.0);
    }

    /// Says of each conversation which mochi has it in hand, and in a list of several projects which one it is of.
    fn name_hands(&mut self, view: &View) {
        let hands: HashMap<_, _> = view.machines.stores().map(|(seat, store)| (seat, hand::of_all(store))).collect();
        let listing = &mut self.listing;
        for card in listing.cards.iter_mut().chain(&mut listing.idle).chain(&mut listing.parts) {
            let placed = card.project.is_none() && is_mixed(view, &card.rows);
            for row in card.rows.iter_mut().chain(&mut card.done).chain(&mut card.archived) {
                let mochi = hands.get(&row.seat).and_then(|hands| hands.get(&row.thread)).copied();
                (row.mochi, row.placed) = (mochi, placed);
            }
        }
    }

    /// Puts the projects where all is at work before the others. None changes its place under the pointer.
    fn gather(&mut self, view: &View, still: bool) {
        let display = self.display();
        let mut busy = std::mem::take(&mut self.busy);
        if display.recent || display.categories {
            return;
        }
        if !still {
            let cards = self.listing.cards.iter().filter(|card| self.is_at_work(view, card));
            busy = cards.filter_map(|card| card.project).collect();
        }
        self.listing.cards.sort_by_key(|card| card.project.is_none_or(|project| !busy.contains(&project)));
        self.busy = busy;
    }

    pub(super) fn is_busy(&self, card: &Card) -> bool {
        card.project.is_some_and(|project| self.busy.contains(&project))
    }

    /// Puts a project a place higher or lower: from then on the order is the person's.
    pub fn shift(&mut self, project: ProjectId, up: bool) {
        let shown = || self.listing.cards.iter().chain(&self.listing.idle);
        let mut order: Vec<_> = shown().filter_map(|card| card.project).collect();
        let Some(from) = order.iter().position(|id| *id == project) else {
            return;
        };
        let to = if up { from.saturating_sub(1) } else { (from + 1).min(order.len() - 1) };
        // Beside one of another category it would stay where it is.
        let category =
            |project| shown().find(|card| card.project == Some(project)).and_then(|card| card.category.as_ref());
        if category(order[from]) != category(order[to]) {
            return;
        }
        order.swap(from, to);
        let order = slots(&self.kept.order, &order);
        (self.kept.order, self.kept.display.own_order, self.made) = (order, true, None);
    }

    /// Every conversation that is listed, whatever is folded.
    pub fn listed(&mut self, ui: &Ui, view: &View) -> impl Iterator<Item = &Row> + use<'_> {
        if self.is_away(view.machines) {
            self.refresh(ui, view, Rect::NOTHING);
        }
        self.listing.cards.iter().chain(&self.listing.idle).flat_map(|card| &card.rows)
    }
}

/// Whether two of these are of different projects, or have the same title.
fn is_mixed(view: &View, rows: &[Row]) -> bool {
    let thread = |row: &Row| view.machines.store(row.seat)?.thread(row.thread);
    let Some(first) = rows.first() else { return false };
    let project = |row: &Row| (row.seat, thread(row).and_then(|thread| thread.project_id));
    let mut titles = HashSet::new();
    rows.iter()
        .any(|row| project(row) != project(first) || !thread(row).is_none_or(|thread| titles.insert(&thread.title)))
}
