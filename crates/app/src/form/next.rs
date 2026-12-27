//! What is put beside the title or the line that comes next: a sign, what it is about, a lock.

use super::{Form, PAD};
use crate::{app::Order, tip};
use egui::{Pos2, UiBuilder, vec2};
use std::mem;

impl Form<'_> {
    /// Lines without a card, as wide as the words over them.
    pub fn bare(&mut self, inside: impl FnOnce(&mut Form)) {
        let Self { ui, view, written, orders, .. } = self;
        let place = ui.available_rect_before_wrap().expand2(vec2(PAD, 0.0));
        let mut lines = ui.new_child(UiBuilder::new().max_rect(place));
        inside(&mut Form::new(&mut lines, *view, (written, orders), true));
        ui.allocate_space(vec2(ui.available_width(), lines.min_rect().height()));
    }

    /// The same in a small card.
    pub fn small(&mut self, inside: impl FnOnce(&mut Form)) {
        self.bare(|form| {
            form.small = true;
            inside(form);
        });
    }

    /// Puts an explanation behind the `i` of the title or of the line that comes next.
    pub fn about(&mut self, text: &'static str) {
        self.explain([("", text)]);
    }

    /// The same with several things to say, each of what it names.
    pub fn explain(&mut self, said: impl IntoIterator<Item = (&'static str, &'static str)>) {
        self.tip.extend(said);
    }

    /// Puts a button at the end of the title that comes next, which asks once more for what is under it.
    pub fn again(&mut self, name: &'static str, order: Order) {
        self.again = Some((name, order));
    }

    /// Puts a sign before the name of the line that comes next.
    pub fn sign(&mut self, sign: char) {
        self.sign = Some(sign);
    }

    /// Puts a lock beside the title or the line that comes next, when somebody else decides what it sets.
    pub fn lock(&mut self, why: Option<String>) {
        self.lock = why;
    }

    /// The `i` of what stands before it and its lock, when there is something to say. Says how much room they took.
    pub(super) fn tip(&mut self, left: Pos2, topic: &str) -> f32 {
        let (room, set, said) = (self.tips(), self.view.set, mem::take(&mut self.tip));
        let about = if said.is_empty() { 0.0 } else { tip::ROOM };
        if about > 0.0 {
            tip::show(self.ui, set, left, topic, &said);
        }
        if let Some(why) = self.lock.take() {
            tip::lock(self.ui, set, left + vec2(about, 0.0), &why);
        }
        room
    }

    /// The room of the `i` and of the lock that come next.
    pub(super) fn tips(&self) -> f32 {
        f32::from(u8::from(!self.tip.is_empty()) + u8::from(self.lock.is_some())) * tip::ROOM
    }
}
