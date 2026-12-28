//! What is on top of the box, and the room that both take.

use super::{Composer, field};
use crate::{
    app::{Order, Shown, View},
    asks, limit, moving, ongoing,
    sheet::Sheet,
    store::Request,
    waiting,
};
use egui::{Rect, ScrollArea, Sense, Ui, UiBuilder};

/// The rows that are unfolded at the head of the box, or over it. Those that `room` is too short for are scrolled to:
/// says whether some are still below.
pub(super) fn unfolded(ui: &mut Ui, what: &str, list: &Sheet, room: Rect, orders: &mut Vec<Order>) -> bool {
    ui.scope_builder(UiBuilder::new().max_rect(room).id_salt(what), |ui| {
        let seen = ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let at = ui.allocate_exact_size(list.size, Sense::hover()).0.min;
            list.draw(ui, field().with(what), at, orders);
        });
        seen.content_size.y - seen.state.clamped_offset().y > room.height() + 1.0
    })
    .inner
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
            // The button of the box answers or sends then, and stops nothing.
            let answers = self.asked(view.store, id).and_then(Request::question).is_some();
            let sends = answers || !self.is_blank(view.shown);
            let now = ongoing::Now { sends, told: self.told, open: &mut self.crew };
            let (line, rows) = ongoing::strip(ui, view, open, now, under, orders);
            under.min.y -= line;
            let tall = ongoing::room(&rows);
            if tall > 0.0 {
                let room = Rect::from_min_max(under.min - egui::vec2(0.0, tall), under.right_top());
                unfolded(ui, "those at work", &rows, room, orders);
                under.min.y -= tall;
            }
        }
        if let Some(aside) = self.aside.as_mut().filter(|aside| aside.about.thread_id == id) {
            under.min.y -= aside.show(ui, view, under, orders);
        }
        rect.top() - under.top()
    }
}
