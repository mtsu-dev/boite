//! A wave that changes under the eye: what is new or different goes there from what was drawn, and the rest does not move.

use super::{Bar, between};
use egui::Context;

#[derive(Default)]
pub struct Flow {
    /// As it is drawn.
    bars: Vec<Bar>,
    from: Vec<Bar>,
    to: Vec<Bar>,
    /// When it left for where it goes, and how many seconds that takes.
    since: f64,
    time: f32,
    /// The frame it was drawn in last.
    frame: u64,
}

impl Flow {
    /// Takes it to these bars, in so many seconds. One that nobody saw a frame ago is there at once.
    pub fn go(&mut self, ctx: &Context, to: Vec<Bar>, time: f32) {
        let (now, frame) = (ctx.input(|input| input.time), ctx.cumulative_frame_nr());
        let seen = std::mem::replace(&mut self.frame, frame) + 1 >= frame && !self.bars.is_empty();
        let is_alike = self.to.len() == to.len() && self.to.iter().zip(&to).all(|(a, b)| a.is_like(b));
        self.to = to;
        if !is_alike {
            self.from = std::mem::take(&mut self.bars);
            (self.since, self.time) = (now, time);
        }
        if !seen {
            self.time = 0.0;
        }
        let gone = (now - self.since) as f32;
        self.bars = if gone < self.time {
            ctx.request_repaint();
            between(&self.from, &self.to, eased(gone / self.time))
        } else {
            self.from.clear();
            self.to.clone()
        };
    }

    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    pub fn is_still(&self) -> bool {
        self.bars == self.to
    }
}

/// Fast at first, then slower: how everything of a turn comes to its place.
pub fn eased(way: f32) -> f32 {
    1.0 - (1.0 - way).powi(4)
}
