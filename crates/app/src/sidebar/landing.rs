//! Where the keyboard arrives in the list.

use super::{HEAD, Line, Sidebar, parts};
use crate::{
    app::{Order, View},
    card,
    naming::Named,
    order::{Card, Part},
    row,
    store::Store,
};
use egui::{Context, Id, Rect, Sense, Ui, pos2};

impl Sidebar {
    /// Asks for another name of the project or the conversation that has the keyboard.
    pub fn names(&self, ctx: &Context, store: &Store) -> Option<Order> {
        let focused = ctx.memory(|memory| memory.focused())?;
        let project = store.projects.iter().find(|project| card::id(project.id) == focused && project.kind.is_none());
        if let Some(project) = project {
            return Some(Order::Name(Named::Project(project.id), project.name.clone()));
        }
        let thread = store.threads.iter().find(|thread| row::id(thread.id) == focused)?;
        Some(Order::Name(Named::Row(thread.id), thread.title.clone()))
    }

    /// The conversation on screen when the list has it, else what comes first in the list.
    pub fn land(&mut self, view: &View) -> Option<Id> {
        let open = view.shown.thread().filter(|open| self.rows(view).contains(open));
        let first = self.listing.cards.iter().find(|card| !self.is_shut(card));
        let first = first.and_then(|card| match card.project {
            Some(project) => Some(card::id(project)),
            None => card.rows.first().map(|first| row::id(first.thread)),
        });
        let idle = (!self.listing.idle.is_empty()).then(|| parts::id(Part::Idle));
        self.goal = open.map(row::id).or(first).or(idle);
        self.goal
    }

    /// Brings in view what the keyboard goes to, if it is of this card. What is out of sight is not drawn.
    pub(super) fn reveal<'a>(
        &self,
        ui: &Ui,
        store: &Store,
        (card, place): (&Card, Rect),
        lines: impl Iterator<Item = (&'a Line<'a>, &'a f32)>,
    ) {
        let Some(goal) = self.goal else { return };
        let head = card.project.map(|project| (card::id(project), 0.0, HEAD));
        let rows = lines.filter_map(|(line, top)| match line {
            Line::Row(row) => Some((row::id(row.thread), *top, line.height(store))),
            _ => None,
        });
        if let Some((_, top, tall)) = head.into_iter().chain(rows).find(|(id, ..)| *id == goal) {
            let top = place.top() + top;
            let seen = Rect::from_min_max(pos2(place.left(), top), pos2(place.right(), top + tall));
            ui.scroll_to_rect(seen, None);
            // Out of sight it is drawn in the next frame, and would lose the keyboard in this one.
            if !ui.is_rect_visible(seen) {
                ui.interact(seen, goal, Sense::focusable_noninteractive());
            }
        }
    }
}
