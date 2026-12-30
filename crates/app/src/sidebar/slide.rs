//! The list slides to a new order: what changed places goes from where it was to where it is, all at the same pace.

use super::Sidebar;
use crate::{
    motion::{is_still, since},
    order::Card,
};
use egui::{Context, Id};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    mem,
};

#[derive(Default)]
pub(super) struct Slide {
    /// What the list had, in what order, and what of it was folded.
    layout: Option<u64>,
    began: f64,
    /// How much of the way is left, and where the list begins: what is scrolled does not move.
    left: f32,
    top: f32,
    /// It has another order from this frame on.
    turns: bool,
    /// Where each was drawn last, where each is drawn now, and from how far those that changed places come.
    were: HashMap<Id, f32>,
    are: HashMap<Id, f32>,
    from: HashMap<Id, f32>,
}

impl Slide {
    /// Before the first of them is drawn. A list that is `held` takes its new order without a move.
    pub fn begin(&mut self, ctx: &Context, (layout, top): (u64, f32), held: bool) {
        self.were.clear();
        mem::swap(&mut self.were, &mut self.are);
        self.top = top;
        self.turns = self.layout.replace(layout).is_some_and(|known| known != layout) && !held;
        if self.turns {
            // For who asked for no motion it is in its new order at once.
            (self.began, self.left) = (ctx.input(|input| input.time), if is_still(ctx) { 0.0 } else { 1.0 });
            self.from.clear();
            ctx.request_repaint();
        } else if self.left > 0.0 {
            self.left = 1.0 - since(ctx, self.began);
        }
    }

    /// Whether the list has another order in this frame.
    pub fn turns(&self) -> bool {
        self.turns
    }

    /// How far from its place this one is drawn.
    pub fn off(&self, id: Id, place: f32) -> f32 {
        if self.left == 0.0 {
            return 0.0;
        }
        let place = place - self.top;
        let from = if self.turns { self.were.get(&id).map(|was| was - place) } else { self.from.get(&id).copied() };
        from.map_or(0.0, |from| from * self.left)
    }

    /// It is drawn that far from there.
    pub fn drew(&mut self, id: Id, place: f32, off: f32) {
        self.are.insert(id, place - self.top + off);
        if self.turns {
            self.from.insert(id, off);
        }
    }

    pub fn at(&mut self, id: Id, place: f32) -> f32 {
        let off = self.off(id, place);
        self.drew(id, place, off);
        off
    }

    /// It comes from there, wherever it was: a person put it down at this height, and what is under it came along.
    pub fn comes(&mut self, id: Id, at: f32, under: impl Iterator<Item = Id>) {
        let at = at - self.top;
        if let Some(was) = self.are.insert(id, at) {
            for one in under {
                self.are.entry(one).and_modify(|place| *place += at - was);
            }
        }
    }
}

impl Sidebar {
    /// What the list shows, as a number that changes with the order of it.
    pub(super) fn layout(&self, cards: &[Card], idle: &[Card]) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.display().categories.hash(&mut hasher);
        self.kept.category_order.hash(&mut hasher);
        for card in cards.iter().chain(idle) {
            (card.project, card.part, &card.category, self.is_shut(card)).hash(&mut hasher);
        }
        self.kept.shut.contains("").hash(&mut hasher);
        self.kept.shut.len().hash(&mut hasher);
        hasher.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::RawInput;

    #[test]
    fn what_changed_places_slides_and_then_lies_still() {
        let (ctx, mut slide) = (Context::default(), Slide::default());
        let [one, other] = [Id::unique("one"), Id::unique("other")];
        let mut frame = |time: f64, layout: u64, places: [f32; 2]| {
            let mut off = [0.0; 2];
            let input = RawInput { time: Some(time), ..RawInput::default() };
            let mut frame = ctx.run_ui(input, |ui| {
                slide.begin(ui.ctx(), (layout, 0.0), false);
                off = [slide.at(one, places[0]), slide.at(other, places[1])];
            });
            frame.textures_delta.clear();
            off
        };
        assert_eq!(frame(0.0, 1, [0.0, 50.0]), [0.0; 2], "the first order is there at once");
        assert_eq!(frame(1.0, 1, [0.0, 60.0]), [0.0; 2], "one that grows pushes the next as it does");
        assert_eq!(frame(2.0, 2, [60.0, 0.0]), [-60.0, 60.0], "they begin where they were");
        let half = frame(2.1, 2, [60.0, 0.0]);
        assert!(half[0] > -60.0 && half[0] < 0.0 && half[0] == -half[1], "{half:?}");
        assert_eq!(frame(2.5, 2, [60.0, 0.0]), [0.0; 2]);
        crate::motion::hold(&ctx, true);
        for time in [3.0, 3.1] {
            assert_eq!(frame(time, 3, [0.0, 50.0]), [0.0; 2], "nothing moves for who asked for that");
        }
    }
}
