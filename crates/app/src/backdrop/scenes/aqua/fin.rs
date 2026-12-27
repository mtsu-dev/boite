//! A fin: a thin film over ribs, which bend one after the other.

use super::inks::{Inks, oval};
use crate::backdrop::{
    hue::{Chance, Paint, linear, paint},
    pen::Pen,
    sums::{cos, count, sin, square},
};
use std::f64::consts::PI;

/// A rib, from the body to its end: where it begins, the two points it goes by, and where it ends.
type Rib = [f64; 8];

pub const TAIL: [Rib; 11] = [
    [79.0, -9.0, 151.0, -17.0, 140.0, -130.0, 282.0, -83.0],
    [83.0, -8.0, 144.0, -11.0, 159.0, -123.0, 251.0, -82.0],
    [85.0, -6.0, 131.0, -4.0, 168.0, -106.0, 244.0, -66.0],
    [86.0, -5.0, 149.0, -5.0, 191.0, -94.0, 231.0, -44.0],
    [88.0, -3.0, 151.0, -8.0, 171.0, -54.0, 208.0, -30.0],
    [89.0, 0.0, 146.0, -8.0, 161.0, -26.0, 196.0, -6.0],
    [87.0, 3.0, 155.0, 8.0, 183.0, 16.0, 221.0, -4.0],
    [84.0, 5.0, 157.0, 12.0, 197.0, 47.0, 247.0, 11.0],
    [82.0, 7.0, 148.0, 19.0, 202.0, 79.0, 253.0, 26.0],
    [78.0, 8.0, 146.0, 20.0, 186.0, 115.0, 268.0, 42.0],
    [78.0, 8.0, 147.0, 22.0, 187.0, 131.0, 284.0, 38.0],
];
pub const BACK: [Rib; 6] = [
    [-35.0, -40.0, 4.0, -94.0, 77.0, -131.0, 176.0, -59.0],
    [-24.0, -41.0, 18.0, -100.0, 84.0, -110.0, 141.0, -71.0],
    [0.0, -42.0, 45.0, -99.0, 90.0, -84.0, 134.0, -53.0],
    [22.0, -31.0, 68.0, -65.0, 86.0, -42.0, 112.0, -39.0],
    [45.0, -18.0, 79.0, -32.0, 90.0, -17.0, 106.0, -28.0],
    [54.0, -13.0, 82.0, -17.0, 86.0, -14.0, 101.0, -22.0],
];
pub const BELLY: [Rib; 5] = [
    [-33.0, 39.0, 4.0, 91.0, 93.0, 142.0, 178.0, 77.0],
    [-16.0, 36.0, 23.0, 87.0, 84.0, 108.0, 148.0, 74.0],
    [8.0, 31.0, 37.0, 75.0, 111.0, 62.0, 130.0, 49.0],
    [30.0, 24.0, 66.0, 55.0, 115.0, 31.0, 118.0, 36.0],
    [51.0, 13.0, 71.0, 31.0, 99.0, 15.0, 113.0, 24.0],
];
pub const WING: [Rib; 4] = [
    [-34.0, 5.0, -12.0, 6.0, 8.0, 2.0, 43.0, 20.0],
    [-34.0, 10.0, -20.0, 22.0, 17.0, 21.0, 36.0, 33.0],
    [-33.0, 13.0, -21.0, 38.0, 10.0, 37.0, 29.0, 44.0],
    [-35.0, 14.0, -33.0, 45.0, 7.0, 50.0, 24.0, 56.0],
];

pub struct Fin {
    inks: Inks,
    dark: bool,
    amplitude: f64,
    ribs: Vec<Rib>,
    bright: Vec<Paint>,
}

fn at(rib: &Rib, u: f64) -> [f64; 2] {
    let v = 1.0 - u;
    let of = |nth: usize| {
        v * v * v * rib[nth]
            + 3.0 * u * v * v * rib[nth + 2]
            + 3.0 * u * u * v * rib[nth + 4]
            + u * u * u * rib[nth + 6]
    };
    [of(0), of(1)]
}

impl Fin {
    /// Has as many ribs as that, between those that are given.
    pub fn new(inks: Inks, dark: bool, rows: &[Rib], many: usize, amplitude: f64, chance: &mut Chance) -> Self {
        let rib = |i: f64| {
            let v = i / many as f64 * (rows.len() - 1) as f64;
            let k = (v as usize).min(rows.len() - 2);
            let u = v - k as f64;
            let mut rib: Rib = std::array::from_fn(|j| {
                let (a, b) = (rows[k.saturating_sub(1)][j], rows[k][j]);
                let (e, d) = (rows[k + 1][j], rows[(k + 2).min(rows.len() - 1)][j]);
                b + 0.5 * u * (e - a + u * (2.0 * a - 5.0 * b + 4.0 * e - d + u * (3.0 * (b - e) + d - a)))
            });
            rib[6] += sin(i * 1.72) * amplitude * 0.085;
            rib
        };
        let lit = if dark { inks.sky } else { inks.blue };
        let mut bright =
            |i: usize| paint(if i.is_multiple_of(3) { inks.white } else { lit }, 0.15 + 0.36 * chance.next());
        Self {
            inks,
            dark,
            amplitude,
            ribs: count(many + 1).map(rib).collect(),
            bright: (0..=many).map(&mut bright).collect(),
        }
    }

    /// The ribs as they are bent now.
    fn bent(&self, phase: f64) -> Vec<Rib> {
        let (many, amplitude) = ((self.ribs.len() - 1) as f64, self.amplitude);
        let bend = |(i, rib): (f64, &Rib)| {
            let l = i / many;
            let wave = phase + l * 0.87;
            let spread = cos(wave - 3.1) * (l - 0.48);
            let mut rib = *rib;
            rib[3] += amplitude * 0.31 * sin(wave);
            rib[4] += amplitude * 0.5 * sin(wave - 1.42);
            rib[5] += amplitude * (0.71 * sin(wave - 1.85) + spread);
            rib[6] += amplitude * (0.73 * cos(wave - 2.95) + 0.25 * sin(phase * 1.14 + l * 15.0));
            rib[7] += amplitude * (sin(wave - 3.52) + spread + 0.21 * sin(phase + l * 18.0));
            rib
        };
        count(self.ribs.len()).zip(&self.ribs).map(bend).collect()
    }

    /// `fine` when it is near enough for all of its ribs to be seen.
    pub fn draw(&self, pen: &mut Pen, phase: f64, shimmer: f64, fine: bool) {
        let Inks { white, blue, ice, sky, deep, .. } = self.inks;
        let ribs = self.bent(phase);
        let film = [
            (0.0, deep, 0.95),
            (0.14, blue, 0.82),
            (0.28, sky, 0.65),
            (0.38, ice, 0.56),
            (0.46, blue, 0.32),
            (0.56, blue, 0.19),
            (0.71, sky, 0.42),
            (0.79, ice, 0.31),
            (0.91, blue, 0.27),
            (1.0, sky, 0.09),
        ];
        section(pen, &ribs);
        pen.fill(&linear([ribs[0][0], ribs[0][1]], [ribs[0][6], ribs[0][7]], &film));
        pen.line(&paint(if self.dark { ice } else { deep }, 0.58), 1.0);
        if fine {
            for band in count(3) {
                gleam(pen, &ribs, band, phase);
                pen.fill(&paint(white, 0.21 - 0.045 * band));
            }
        }
        let (many, step) = (ribs.len() - 1, if fine { 2 } else { 4 });
        for first in (0..many).step_by(step) {
            let share = first as f64 / many as f64;
            let f = sin(share * 22.0 + shimmer) + cos(share * 42.0 - 0.3 * shimmer) * 0.32;
            section(pen, &ribs[first..=(first + step).min(many)]);
            pen.fill(&if f < 0.0 {
                paint(if self.dark { deep } else { blue }, -f * 0.36)
            } else {
                paint(ice, f * 0.27)
            });
        }
        for (i, rib) in ribs.iter().enumerate().step_by(if fine { 1 } else { 2 }) {
            pen.start(rib[0], rib[1]);
            pen.curve(&rib[2..]);
            if i == 0 || i == many {
                pen.line(&paint(white, 0.94), 1.65);
            } else {
                pen.line(&self.bright[i], if i.is_multiple_of(5) { 1.18 } else { 0.54 });
            }
            if fine && i.is_multiple_of(4) {
                self.dew(pen, rib, i, shimmer);
            }
        }
    }

    /// A drop of light on a rib.
    fn dew(&self, pen: &mut Pen, rib: &Rib, nth: usize, shimmer: f64) {
        let i = nth as f64;
        let [x, y] = at(rib, 0.67 + sin(i * 21.6) * 0.18);
        oval(pen, [x, y], [1.25, 1.0], self.inks.white, 0.5 + 0.28 * sin(shimmer + i), 0.0);
        if self.ribs.len() > 32 && nth.is_multiple_of(8) {
            let glow = (0.5 + 0.5 * cos(shimmer * 1.72 + i * 0.84)).powi(4);
            if glow > 0.24 {
                self.inks.jewel(pen, x, y, 1.94, glow);
            }
        }
    }
}

/// Begins a path around the film between these ribs.
fn section(pen: &mut Pen, ribs: &[Rib]) {
    let (Some(first), Some(last)) = (ribs.first(), ribs.last()) else { return };
    pen.start(first[0], first[1]);
    pen.curve(&first[2..]);
    ribs[1..].iter().for_each(|rib| pen.to(rib[6], rib[7]));
    pen.curve(&[last[4], last[5], last[2], last[3], last[0], last[1]]);
    ribs[..ribs.len() - 1].iter().rev().for_each(|rib| pen.to(rib[0], rib[1]));
    pen.close();
}

/// Begins a path around a light that goes across the ribs.
fn gleam(pen: &mut Pen, ribs: &[Rib], band: f64, phase: f64) {
    let many = ribs.len() - 1;
    pen.begin();
    for k in 0..=2 * many {
        let (back, l) = (k > many, if k > many { 2 * many - k } else { k });
        let v = l as f64 / many as f64;
        let wide = if back { 0.054 * square(sin(PI * v)) } else { 0.0 };
        let [x, y] = at(&ribs[l], 0.29 + band * 0.26 + 0.039 * cos(v * 9.0 + phase * 0.57 + band) + wide);
        pen.to(x, y);
    }
    pen.close();
}
