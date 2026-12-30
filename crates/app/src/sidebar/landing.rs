//! Where the keyboard arrives in the list.

use super::{HEAD, Line, Sidebar, parts};
use crate::{
    app::{Order, Seat, View},
    card,
    naming::Named,
    order::{Card, Part},
    row,
};
use api::{ProjectId, ThreadId};
use egui::{Context, Event, Id, Rect, Sense, Ui, pos2};

/// What a row keeps clear of at the foot of the list.
const FOOT: f32 = 42.0;
/// How long the list may take to find its place, in seconds.
const SETTLES: f64 = 1.0;

/// How far a conversation that came on screen is on its way into view.
#[derive(Clone, Copy, Default)]
pub(super) enum Comes {
    #[default]
    Done,
    /// The list does not have it yet.
    Awaited,
    Until(f64),
}

/// Whether a person does something: what they look at is theirs from there.
fn is_act(event: &Event) -> bool {
    matches!(
        event,
        Event::MouseWheel { .. } | Event::Key { pressed: true, .. } | Event::PointerButton { pressed: true, .. }
    )
}

impl Sidebar {
    /// Asks for another name of the project or the conversation that has the keyboard.
    pub fn names(&self, ctx: &Context, view: &View) -> Option<Order> {
        let focused = ctx.memory(|memory| memory.focused())?;
        let mut projects = view.machines.stores().flat_map(|(_, store)| &store.projects);
        let project = projects.find(|project| card::id(project.id) == focused && project.kind.is_none());
        if let Some(project) = project {
            return Some(Order::Name(Named::Project(project.id), project.name.clone()));
        }
        let mut threads = view.machines.stores().flat_map(|(_, store)| store.threads.iter());
        let thread = threads.find(|thread| [row::id(thread.id), row::id(thread.id).with("desk")].contains(&focused))?;
        Some(Order::Name(Named::Row(thread.id), thread.title.clone()))
    }

    /// What has the keyboard when it goes to this project, which is brought in view.
    pub fn goes_to(&mut self, project: ProjectId) -> Id {
        self.goal = Some(card::id(project));
        card::id(project)
    }

    /// The conversation on screen when the list has it, else what comes first in the list.
    pub fn land(&mut self, view: &View) -> Option<Id> {
        let open = view.shown.thread().filter(|open| self.rows(view).contains(&(view.seat, *open)));
        let first = self.listing.cards.iter().find(|card| !self.is_shut(card));
        let first = first.and_then(|card| match card.project {
            Some(project) => Some(card::id(project)),
            None => card.rows.first().map(|first| row::id(first.thread)),
        });
        let idle = (!self.listing.idle.is_empty()).then(|| parts::id(Part::Idle));
        self.goal = open.map(row::id).or(first).or(idle);
        self.goal
    }

    /// A conversation that comes on screen is brought in view, and kept there while the list takes its place around it,
    /// unless a person does something else. Its place in the list may come later. One that was clicked in the list is in
    /// view: nothing moves for it.
    pub(super) fn comes(&mut self, ui: &Ui, view: &View, is_same: bool) {
        let open = view.shown.thread().map(|thread| (view.seat, thread));
        let is_new = open != self.came;
        if is_new {
            (self.came, self.comes) = (open, if self.stays.in_place { Comes::Done } else { Comes::Awaited });
        }
        let Some(open) = open else { return };
        let (now, acts) = ui.input(|input| (input.time, input.events.iter().any(is_act)));
        match self.comes {
            Comes::Awaited if is_new || !is_same => {
                let is_listed = self.has_under(open) || self.rows(view).contains(&open);
                if !is_listed && self.has_no_place(view) {
                    self.stays.mochis.extend(self.mochis.with(open).min());
                }
                if is_listed || self.has_under(open) {
                    self.comes = Comes::Until(now + SETTLES);
                }
            }
            Comes::Until(end) if now > end || acts => self.comes = Comes::Done,
            _ => {}
        }
        if matches!(self.comes, Comes::Until(_)) {
            let row = row::id(open.1);
            self.goal = self.goal.or(Some(if self.has_under(open) { row.with("desk") } else { row }));
        }
    }

    /// Whether the project of what is on screen shows none of its conversations, however long one waits: it is folded, or
    /// not of this list. A mochi that has it in hand shows it then.
    fn has_no_place(&self, view: &View) -> bool {
        let mut cards = self.listing.cards.iter().chain(&self.listing.idle);
        let card = cards.find(|card| card.project.is_some() && card.project == view.store.here);
        view.store.is_told() && card.is_none_or(|card| self.is_folded(card))
    }

    /// Whether it is a line under its mochi.
    pub(super) fn has_under(&self, open: (Seat, ThreadId)) -> bool {
        !self.kept.mochis_shut && self.mochis.has_row(open, &self.stays.mochis)
    }

    /// Brings in view what the keyboard goes to, if it is of this card, and says where that is.
    pub(super) fn reveal<'a>(
        &self,
        ui: &Ui,
        view: &View,
        (card, place): (&Card, Rect),
        lines: impl Iterator<Item = (&'a Line<'a>, &'a f32)>,
    ) -> Option<Rect> {
        let goal = self.goal?;
        let head = card.project.map(|project| (card::id(project), 0.0, HEAD));
        let rows = lines.filter_map(|(line, top)| match line {
            Line::Row(row) => Some((row::id(row.thread), *top, line.height(view))),
            _ => None,
        });
        let goal_is_row = head.is_some_and(|(id, ..)| id != goal);
        let (_, top, tall) = head.into_iter().chain(rows).find(|(id, ..)| *id == goal)?;
        let top = place.top() + top;
        let seen = Rect::from_min_max(pos2(place.left(), top), pos2(place.right(), top + tall));
        // The head of the card stays over its rows, and the last ones melt at the foot.
        let head = if goal_is_row { HEAD } else { 0.0 };
        let clear = Rect::from_x_y_ranges(seen.x_range(), seen.top() - head..=seen.bottom() + FOOT);
        ui.scroll_to_rect(clear, None);
        Some(seen)
    }

    /// Out of sight, what the keyboard goes to is drawn in the next frame, and would lose it in this one. One that is on
    /// its way to another place can be in sight before that place is.
    pub(super) fn stands_in(&self, ui: &Ui, away: Option<Rect>) {
        if let Some((place, goal)) = away.zip(self.goal) {
            ui.interact(place, goal, Sense::focusable_noninteractive());
        }
    }
}
