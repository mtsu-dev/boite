//! What is on top of the box, and the room that both take.

use super::{Composer, field};
use crate::{
    app::{Order, Shown, View},
    asks, limit, moving, ongoing,
    sheet::Sheet,
    waiting,
};
use egui::{Rect, ScrollArea, Sense, Ui, UiBuilder};

/// The tasks that are unfolded at the head of the box. Those that `room` is too short for are scrolled to.
pub(super) fn unfolded(ui: &mut Ui, list: Sheet, room: Rect, orders: &mut Vec<Order>) {
    ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("list"), |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let at = ui.allocate_exact_size(list.size, Sense::hover()).0.min;
            list.draw(ui, field().with("list"), at, orders);
        });
    });
}

impl Composer {
    /// Where it begins and ends, which the conversation above it follows.
    pub(super) fn takes(&mut self, ui: &Ui, top: f32, bottom: f32) {
        self.top = top;
        // The page of a new conversation stands by this height: what a sum rounds off is no other one.
        if (self.height - (bottom - top)).abs() > 0.1 {
            self.height = bottom - top;
            // The conversation ends higher or lower: this frame is already wrong.
            ui.ctx().request_discard("the box has another height");
        }
    }

    /// What is on top of the box: what waits to be sent, then what stopped. Says how much room it takes.
    pub(super) fn above(&mut self, ui: &mut Ui, view: &View, rect: Rect, orders: &mut Vec<Order>) -> f32 {
        let mut under = rect;
        if let Shown::Thread(id) = view.shown {
            under.min.y -= self.secret.show(ui, view, id, under, orders);
        }
        if let Some(written) = self.drafts.get(view.shown) {
            under.min.y -= waiting::show(ui, view, written, under, orders);
        }
        let Shown::Thread(id) = view.shown else {
            return rect.top() - under.top();
        };
        if self.away {
            under.min.y -= asks::pill::show(ui, view, under, orders);
        }
        if let Some(thread) = view.store.thread(id) {
            under.min.y -= moving::show(ui, view, thread, under, orders);
            under.min.y -= limit::show(ui, view, thread, under, orders);
        }
        if let Some(open) = view.store.open.as_ref().filter(|open| open.thread == id) {
            under.min.y -= ongoing::team(ui, view, open, under, orders);
        }
        if let Some(aside) = self.aside.as_mut().filter(|aside| aside.about.thread_id == id) {
            under.min.y -= aside.show(ui, view, under, orders);
        }
        rect.top() - under.top()
    }
}
