//! The bay: its colours, where its sun and its sea are, and the few shapes that everything in it is made of.

use crate::backdrop::{
    Page,
    hue::{Paint, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
};

/// How much more is drawn on each side, for what moves.
pub const PAD: f64 = 100.0;

#[derive(Clone, Copy)]
pub struct Bay {
    pub page: Page,
    pub night: Rgb,
    pub white: Rgb,
    pub accent: Rgb,
    pub fog: Rgb,
    pub silver: Rgb,
    /// How high the end of the road is, then the sea, and the sun with its radius.
    pub end: f64,
    pub sea: f64,
    pub sun: [f64; 2],
    pub radius: f64,
}

impl Bay {
    pub fn new(page: &Page) -> Self {
        let Page { w, paper, ink, accent, dark, phone, .. } = *page;
        let (night, white) = if dark { (paper, ink) } else { (ink, paper) };
        let end = if phone { 518.0 } else { 566.0 };
        let sea = end - if phone { 18.0 } else { 24.0 };
        Self {
            page: *page,
            night,
            white,
            accent,
            fog: mix(accent, white, if dark { 0.46 } else { 0.77 }),
            silver: mix(accent, white, 0.84),
            end,
            sea,
            sun: [w * if phone { 0.801 } else { 0.883 }, sea - if phone { 29.0 } else { 31.0 }],
            radius: if phone { 35.0 } else { 53.0 },
        }
    }

    pub fn grey(&self, much: f64) -> Rgb {
        mix(self.night, self.white, much)
    }

    pub fn tint(&self, much: f64) -> Rgb {
        mix(self.night, self.accent, much)
    }

    pub fn hot(&self, much: f64) -> Rgb {
        mix(self.accent, self.white, much)
    }

    /// Of the page with what is beside it.
    pub fn wide(&self) -> f64 {
        self.page.w + 2.0 * PAD
    }

    /// The light of a lamp, that is put down everywhere.
    pub fn flare(&self) -> Sheet {
        sheet(128.0, 96.0, |pen| {
            glow(pen, [64.0, 48.0], [48.0; 2], self.accent, 0.44);
            glow(pen, [64.0, 48.0], [22.0; 2], self.accent, 0.67);
            glow(pen, [64.0, 48.0], [64.0, 2.4], self.hot(0.2), 0.9);
            glow(pen, [64.0, 48.0], [11.0, 8.0], self.silver, 0.95);
            pen.rect(&plain(self.white), 60.0, 46.0, 8.0, 4.0);
        })
    }
}

pub fn plain(ink: Rgb) -> Paint {
    paint(ink, 1.0)
}

/// From one height to another.
pub fn falls(from: f64, to: f64, stops: &[(f64, Rgb, f64)]) -> Paint {
    linear([0.0, from], [0.0, to], stops)
}

pub fn light(pen: &mut Pen, flare: &Sheet, [x, y]: [f64; 2], radius: f64, alpha: f64) {
    pen.alpha = alpha.clamp(0.0, 1.0);
    pen.fit(flare, x - 1.33 * radius, y - radius, 2.66 * radius, 2.0 * radius);
    pen.alpha = 1.0;
}

pub fn glow(pen: &mut Pen, at: [f64; 2], size: [f64; 2], ink: Rgb, alpha: f64) {
    let stops = [(0.0, ink, alpha), (0.24, ink, alpha * 0.63), (0.55, ink, alpha * 0.24), (1.0, ink, 0.0)];
    pen.wash(at, size, 0.0, 0.0, &stops);
}

pub fn poly(pen: &mut Pen, points: &[[f64; 2]], with: &Paint) {
    pen.lines(points);
    pen.fill(with);
}

pub fn line(pen: &mut Pen, points: &[[f64; 2]], ink: Rgb, wide: f64, alpha: f64) {
    pen.lines(points);
    pen.line(&paint(ink, alpha), wide);
}

/// A rectangle whose place comes first.
pub fn bar(pen: &mut Pen, [x, y, wide, tall]: [f64; 4], ink: Rgb, alpha: f64) {
    pen.rect(&paint(ink, alpha), x, y, wide, tall);
}
