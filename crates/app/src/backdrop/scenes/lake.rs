//! A lake at the foot of mountains. The bank is drawn once; each row of the water looks at it through two waves that
//! go different ways.

mod bank;
mod trees;

use crate::backdrop::{
    Input, Page, Scene, Tap,
    hue::{Chance, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, exp, sin, square, wrap},
};
use std::f64::consts::PI;

/// Where each bird is after the first, and how large.
const FLOCK: [[f64; 3]; 7] = [
    [0.0, 0.0, 9.0],
    [39.0, -17.0, 13.0],
    [80.0, -25.0, 17.0],
    [128.0, -12.0, 10.0],
    [164.0, 1.0, 7.0],
    [194.0, 15.0, 6.0],
    [245.0, 21.0, 5.0],
];
const FEW: [[f64; 3]; 5] =
    [[0.0, 0.0, 6.0], [34.0, -16.0, 10.0], [66.0, -5.0, 6.0], [84.0, 6.0, 4.0], [114.0, 12.0, 4.0]];

/// Where things are, and what they are painted with.
#[derive(Clone, Copy)]
pub struct Place {
    page: Page,
    shore: f64,
    sun: [f64; 2],
    sun_radius: f64,
    house: [f64; 2],
    light: Rgb,
    cold: Rgb,
    window: Rgb,
}

pub struct Lake {
    place: Place,
    bank: Sheet,
    shade: Sheet,
    sparks: Vec<[f64; 5]>,
    stars: Vec<[f64; 4]>,
    /// How much each row of the water is off.
    rows: Vec<f64>,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { w, h, paper, ink, accent, dark, phone } = *page;
    let shore = if phone { 553.0 } else { 650.0 };
    let light = mix(accent, ink, 0.42);
    let place = Place {
        page: *page,
        shore,
        sun: [w * if phone { 0.715 } else { 0.735 }, shore - if phone { 72.0 } else { 84.0 }],
        sun_radius: if phone { 33.0 } else { 51.0 },
        house: if phone { [w * 0.244, shore - 9.0] } else { [w * 0.31, shore - 16.0] },
        light,
        cold: mix(accent, ink, 0.36),
        window: if dark { light } else { mix(paper, accent, 0.25) },
    };
    let mut chance = Chance(4139);
    let bank = bank::bank(&place, &mut chance);
    let mut spark = || {
        let [x, y, q, b, s] = std::array::from_fn(|_| chance.next());
        [x, y.powf(1.4), q, b, s]
    };
    let sparks = (0..if phone { 198 } else { 520 }).map(|_| spark()).collect();
    let mut star = || {
        let [x, y, a, b] = std::array::from_fn(|_| chance.next());
        [x * w, 15.0 + y * 169.0, a, b]
    };
    let stars = (0..if phone { 6 } else { 14 }).map(|_| star()).collect();
    let deep = h - shore;
    let shade = sheet(w, deep, |pen| {
        let stops = [(0.0, paper, 0.18), (0.22, paper, 0.31), (0.69, paper, 0.62), (1.0, paper, 0.81)];
        pen.rect(&linear([0.0, 0.0], [0.0, deep], &stops), 0.0, 0.0, w, deep);
        pen.grain([w, deep], [ink, paper], 891, 0.02);
    });
    let rows = (0..deep as usize).map(|_| chance.next() - 0.5).collect();
    Box::new(Lake { place, bank, shade, sparks, stars, rows })
}

impl Scene for Lake {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        pen.put(&self.bank, 0.0, 0.0);
        self.sky(pen, t);
        self.birds(pen, t, p);
        self.smoke(pen, t);
        self.water(pen, t);
        pen.put(&self.shade, 0.0, self.place.shore);
        self.glints(pen, t);
        self.rings(pen, t, p);
    }
}

impl Lake {
    fn sky(&self, pen: &mut Pen, t: f64) {
        let accent = self.place.page.accent;
        for &[x, y, a, b] in &self.stars {
            let glint = (0.5 + 0.5 * sin(a * 50.0 + t * 1.4)).powi(6);
            pen.disk(x, y, 0.9 + b, accent, 0.08 + glint * 0.79);
            if b > 0.5 {
                let ink = paint(accent, glint * 0.36);
                pen.rect(&ink, x - 4.0, y - 0.5, 8.0, 1.0);
                pen.rect(&ink, x - 0.5, y - 4.0, 1.0, 8.0);
            }
        }
    }

    fn birds(&self, pen: &mut Pen, t: f64, p: &Input) {
        let Page { w, phone, .. } = self.place.page;
        let (apart, fast, high) = if phone { (76.0, 10.0, 112.0) } else { (169.0, 21.0, 129.0) };
        let lead = wrap(apart + 315.0 + t * fast, w + 380.0) - 315.0;
        let flock: &[[f64; 3]] = if phone { &FEW } else { &FLOCK };
        for (nth, [off, row, size]) in count(flock.len()).zip(flock) {
            let x = lead + off - 24.0;
            let y = high + row + sin(0.023 * x + 0.3 * t) * 6.0;
            let dy = sin(t * (3.25 + nth * 0.23) + nth * 2.0) * 0.36 - 0.19;
            let shy = exp(-(square(p.x - x) + square(p.y - y)) / 11400.0) * p.power;
            pen.save_at(x, y - shy * 23.0, 0.15 * cos(nth * 3.0 + 0.4 * t) - 0.28 * shy, *size, *size);
            pen.start(-1.0, dy);
            pen.by([-0.45, dy - 0.14], [0.0, -0.045]);
            pen.by([0.47, dy - 0.25], [1.0, dy + 0.036]);
            pen.by([0.5, dy - 0.04], [0.08, 0.15]);
            pen.to(-0.08, 0.15);
            pen.by([-0.56, dy - 0.01], [-1.0, dy]);
            pen.fill(&paint(self.place.cold, 0.49 + size * 0.018));
            pen.restore();
        }
    }

    /// From the chimney.
    fn smoke(&self, pen: &mut Pen, t: f64) {
        let Page { ink, phone, .. } = self.place.page;
        let (k, [x, y]) = (if phone { 0.69 } else { 1.0 }, self.place.house);
        for nth in count(26) {
            let f = wrap(nth / 26.0 + t * 0.13, 1.0);
            let x = x - 6.0 * k + f * 32.0 * k + sin(7.0 * f + t) * f * 5.0;
            pen.disk(x, y - k * (42.0 + f * 49.0), (0.7 + f * 5.0) * k, ink, 0.06 * (1.0 - f));
        }
    }

    fn water(&self, pen: &mut Pen, t: f64) {
        let (w, shore) = (self.place.page.w, self.place.shore);
        for (y, off) in count(self.rows.len()).zip(&self.rows) {
            let z = y / self.rows.len() as f64;
            let swirl = sin(y * 0.34 + 1.12 * t) + cos(y * 1.32 - 0.79 * t) * 0.46 + sin(y * 0.131 - 1.6 * t) * 0.38;
            let across = (swirl + off) * (1.9 + z * 13.0);
            let up = y * (0.86 + 0.018 * swirl) + (2.0 + z * 6.0) * (swirl + off);
            let row = shore - 1.0 - up.max(0.0).round();
            pen.cut(&self.bank, [0.0, row, w, 1.0], [across - 30.0, shore + y, w + 60.0, 1.0]);
        }
    }

    fn glints(&self, pen: &mut Pen, t: f64) {
        let Place { page: Page { w, accent, phone, .. }, shore, sun, sun_radius, house, light, window, .. } =
            self.place;
        let deep = self.rows.len() as f64;
        for &[u, d, q, b, s] in &self.sparks {
            let glint = square(0.5 + 0.5 * sin(t * (0.7 + q * 1.6) + b * 38.0));
            let x = w * u + sin(t + q * 78.0) * (2.0 + d * 6.0);
            let path = exp(-square((x - sun[0]) / (sun_radius * (0.55 + d * 1.3))));
            let strong = (0.06 + 0.34 * glint) * (0.56 + path * 1.9) * (1.0 - d * 0.8);
            let ink = paint(if path > 0.3 { light } else { accent }, strong);
            pen.rect(&ink, x, shore + deep * d, 1.0 + q * (14.0 + 12.0 * d), 0.42 + s * 1.16);
        }
        let scale = if phone { 0.68 } else { 1.0 };
        for (x, ink) in [(sun[0], light), (house[0], window)] {
            for nth in count(44) {
                let z = (nth / 44.0).powf(1.37);
                let strong = square(0.5 + 0.5 * sin(t * (0.6 + (nth % 4.0) * 0.4) + nth * 13.9));
                let x = x + (sin(74.0 * nth + 0.6 * t) * (0.54 + z) * 25.0 - 6.0) * scale;
                let ink = paint(ink, strong * 0.65 * (1.0 - z));
                pen.rect(&ink, x, shore + z * deep * 0.95, scale * (4.0 + strong * 13.0), 1.2);
            }
        }
    }

    /// Around the pointer, and where the water was touched.
    fn rings(&self, pen: &mut Pen, t: f64, p: &Input) {
        let Place { page: Page { w, h, phone, .. }, shore, light, .. } = self.place;
        pen.save();
        pen.lines(&[[0.0, shore], [w, shore], [w, h], [0.0, h]]);
        pen.clip();
        if p.power > 0.01 && p.y > shore {
            for nth in count(2) {
                let phase = wrap(t * 0.72 + nth / 2.0, 1.0);
                let span = if phone { 31.0 } else { 47.0 } * phase + 3.0;
                pen.egg([p.x, p.y], [span, span * 0.24], 0.0);
                pen.line(&paint(light, 0.54 * p.power * sin(PI * phase)), 1.3);
            }
        }
        for Tap { x, y, age } in p.taps.iter().filter(|tap| tap.y >= shore - 32.0) {
            for since in count(4).map(|nth| age - 0.21 * nth).filter(|since| *since > 0.0 && *since < 3.0) {
                let size = 86.0 * since.powf(0.72) * if phone { 0.52 } else { 1.0 };
                pen.egg([*x, *y], [size, size * 0.24], 0.0);
                pen.line(&paint(light, 0.78 * square(1.0 - since / 3.0)), 1.6);
            }
        }
        pen.restore();
    }
}
