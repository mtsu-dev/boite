//! What lies over the page: the shade it casts, and the veil on what it leaves behind.

use super::{
    ACCENT, ACCENTED, HUES, Theme,
    mix::{blend, number},
    oklch, veil,
};
use egui::{Color32, CornerRadius, Frame, Painter, Rect, Shadow, Shape, Style};

/// The ground of a menu, which egui sets apart from the page as little as a tip.
pub fn raised(style: &Style) -> Frame {
    Frame::popup(style).shadow(style.visuals.window_shadow)
}

impl Theme {
    /// The ground of what lies over the page. It hides all of it, and is a step darker beside a frame that something
    /// shows through: on its own raised fill it would read lighter than what the material darkens around it.
    pub fn overlay(&self) -> Color32 {
        if self.glass { blend(number(self.background), number(self.surface_2), 0.55) } else { self.surface_2 }
    }

    /// Over what a panel without room beside it leaves behind.
    pub fn scrim(&self) -> Color32 {
        if self.dark { veil(6, 6, 8, 140) } else { veil(20, 20, 24, 89) }
    }

    /// What a mochi has of its own beside the accent, from the other side of the wheel.
    pub fn resident(&self) -> Color32 {
        let is_own = |(_, both): &(&f32, &(Self, Self))| self.accent == both.0.accent || self.accent == both.1.accent;
        let hue = HUES.iter().zip(ACCENTED.iter()).find(is_own).map_or(HUES[ACCENT], |(hue, _)| *hue);
        oklch(0.66, 0.15, hue + 115.0)
    }

    /// The edge of what is over the page, on its own ground: a stroke of egui lies on what is behind instead.
    pub fn over_edge(&self) -> Color32 {
        self.overlay().blend(self.edge).lerp_to_gamma(self.foreground, 0.06)
    }

    /// A box to tick that is only read: its ground, its edge, and the ground of a ticked one.
    pub fn read_box(&self) -> [Color32; 3] {
        let [ground, edge, ticked] = if self.dark { [0.12, 0.29, 0.38] } else { [0.03, 0.19, 0.19] };
        [ground, edge, ticked].map(|share| self.surface_2.lerp_to_gamma(self.foreground, share))
    }

    /// Of a card or a menu over the page.
    pub fn shadow(&self) -> Shadow {
        Shadow { offset: [0, 12], blur: 36, spread: 0, color: self.shadow }
    }

    /// Of a tip, which is lower than the blur of the others: egui draws the corners of such a one as lines.
    pub(super) fn low_shadow(&self) -> Shadow {
        Shadow { offset: [0, 4], blur: 14, spread: 0, color: self.shadow }
    }

    /// Under what a person wrote or has to answer, which rests on the page.
    pub fn rest(&self, rect: Rect, corners: CornerRadius) -> Shape {
        let (far, near) = if self.dark { (140, 102) } else { (36, 18) };
        let far = Shadow { offset: [0, 6], blur: 14, spread: 0, color: Color32::from_black_alpha(far) };
        let near = Shadow { offset: [0, 1], blur: 2, spread: 0, color: Color32::from_black_alpha(near) };
        Shape::Vec(vec![far.as_shape(rect.shrink(8.0), corners).into(), near.as_shape(rect, corners).into()])
    }

    /// Of what is raised a little from the page it belongs to: it shows under it only.
    pub fn lift(&self, painter: &Painter, rect: Rect, radius: u8) {
        let (far, near) = if self.dark { (153, 89) } else { (41, 15) };
        let far = Shadow { offset: [0, 12], blur: 28, spread: 0, color: Color32::from_black_alpha(far) };
        painter.add(far.as_shape(rect.shrink(12.0), radius.saturating_sub(12)));
        let near = Shadow { offset: [0, 1], blur: 2, spread: 0, color: Color32::from_black_alpha(near) };
        painter.add(near.as_shape(rect, radius));
    }
}
