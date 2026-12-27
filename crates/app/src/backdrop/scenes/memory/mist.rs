//! A cloud that repeats, of a smooth noise that is brightest along narrow ridges.

use crate::backdrop::{
    hue::{Chance, Rgb},
    pen::{Pen, Sheet},
    sums::{smooth, some, square, wrap},
};

const WIDE: usize = 384;
const TALL: usize = 212;

pub struct Mist(Sheet);

/// Between which two of as many points one of these many is, and how far, slow at both ends.
fn between(at: usize, all: usize, points: usize) -> (usize, usize, f64) {
    let at = (at * points) as f64 / all as f64;
    let first = at.floor();
    (first as usize, (first as usize + 1) % points, smooth(at - first))
}

impl Mist {
    pub fn new(seed: u32, points: [usize; 2], density: f64, ink: Rgb) -> Self {
        let mut chance = Chance(seed);
        let mut noise = vec![0.0; WIDE * TALL];
        for fine in 0..6 {
            let [wide, tall] = points.map(|points| points << fine);
            let heights: Vec<_> = (0..wide * tall).map(|_| chance.next() - 0.5).collect();
            let strong = 0.52_f64.powi(fine);
            for (nth, at) in noise.iter_mut().enumerate() {
                let (left, right, x) = between(nth % WIDE, WIDE, wide);
                let (over, under, y) = between(nth / WIDE, TALL, tall);
                let along = |row: usize| heights[row * wide + left] * (1.0 - x) + heights[row * wide + right] * x;
                *at += ((1.0 - y) * along(over) + y * along(under)) * strong;
            }
        }
        let dot = |of: &f64| {
            let strong = 255.0 * density * square(some((of + 0.37) * 1.14));
            [ink[0], ink[1], ink[2], strong.round() as u8]
        };
        Self(Sheet::of(WIDE, TALL, noise.iter().flat_map(dot).collect()))
    }

    /// Puts it there as wide and as tall as that, and again beside itself.
    pub fn drift(&self, pen: &mut Pen, x: f64, y: f64, [wide, tall]: [f64; 2]) {
        let x = -wrap(x, wide);
        pen.fit(&self.0, x, y, wide + 1.0, tall);
        pen.fit(&self.0, x + wide, y, wide + 1.0, tall);
    }
}
