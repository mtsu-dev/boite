//! The colours of the water, and the few shapes that everything in it is made of.

use crate::backdrop::{
    Page,
    hue::{Rgb, mix, paint},
    pen::Pen,
};

#[derive(Clone, Copy)]
pub struct Inks {
    pub white: Rgb,
    pub black: Rgb,
    pub blue: Rgb,
    pub ice: Rgb,
    pub sky: Rgb,
    pub deep: Rgb,
    pub midnight: Rgb,
}

impl Inks {
    pub fn new(page: &Page) -> Self {
        let Page { paper, ink, accent: blue, dark, .. } = *page;
        let (white, black) = if dark { (ink, paper) } else { (paper, ink) };
        Self {
            white,
            black,
            blue,
            ice: mix(blue, white, 0.72),
            sky: mix(blue, white, 0.33),
            deep: mix(black, blue, 0.36),
            midnight: mix(black, blue, 0.13),
        }
    }

    /// A star of light.
    pub fn jewel(&self, pen: &mut Pen, x: f64, y: f64, radius: f64, alpha: f64) {
        haze(pen, [x, y], [radius * 3.2; 2], self.sky, alpha * 0.42, 0.0);
        oval(pen, [x, y], [radius * 0.2, radius * 1.7], self.white, alpha * 0.67, 0.0);
        oval(pen, [x, y], [radius * 1.6, radius * 0.18], self.white, alpha * 0.73, 0.0);
        oval(pen, [x, y], [radius * 0.48; 2], self.white, alpha, 0.0);
    }
}

pub fn oval(pen: &mut Pen, at: [f64; 2], size: [f64; 2], ink: Rgb, alpha: f64, angle: f64) {
    pen.egg(at, size, angle);
    pen.fill(&paint(ink, alpha));
}

pub fn haze(pen: &mut Pen, at: [f64; 2], size: [f64; 2], ink: Rgb, alpha: f64, angle: f64) {
    pen.wash(at, size, angle, 0.0, &[(0.0, ink, alpha), (0.48, ink, alpha * 0.42), (1.0, ink, 0.0)]);
}

/// Begins a path in the letters of SVG.
pub fn path(pen: &mut Pen, outline: &str) {
    pen.begin();
    pen.written(outline);
}
