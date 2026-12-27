//! What is around the fish, drawn once: the light that the waves bend, its beams, the sea, the plants and a bubble.

use super::inks::{Inks, haze, oval, path};
use crate::backdrop::{
    Page,
    hue::{Chance, linear, mix, paint, radial},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, exp, sin, some, square},
};
use std::f64::consts::{FRAC_PI_2, PI};

/// How large a wave is, how close to the next, where it begins, and how it goes from one row to the next: three across
/// the water, then three along it.
const WAVES: [[f64; 4]; 6] = [
    [18.0, 0.042, 0.0, 0.083],
    [26.0, 0.023, FRAC_PI_2, -0.103],
    [8.0, 0.091, 0.0, 0.19],
    [4.0, 0.024, FRAC_PI_2, 0.19],
    [5.0, 0.065, 0.0, -0.105],
    [2.4, 0.091, 0.0, 0.29],
];

/// How much light falls on each place, once waves have bent rays that are as far from each other everywhere.
fn density(wide: usize, tall: usize) -> Vec<f32> {
    const STEP: f64 = 0.47;
    const MARGIN: f64 = 60.0;
    let samples = ((wide as f64 + 2.0 * MARGIN) / STEP).ceil() as usize;
    // The sine of a sum is made of two, so that none is worked out for each ray.
    let along: Vec<_> = count(samples)
        .map(|nth| nth * STEP - MARGIN)
        .map(|u| (u, WAVES.map(|[_, close, begins, _]| (u * close + begins).sin_cos())))
        .collect();
    let mut density = vec![0.0_f32; wide * tall];
    for nth in count(((tall as f64 + 50.0) / 0.42).ceil() as usize) {
        let v = nth * 0.42 - 25.0;
        let row = WAVES.map(|[size, _, _, goes]| (size * cos(v * goes), size * sin(v * goes)));
        for (u, waves) in &along {
            let of = |nth: usize| row[nth].0 * waves[nth].0 + row[nth].1 * waves[nth].1;
            let (x, y) = (u + of(0) + of(1) + of(2), v + of(3) + of(4) + of(5));
            if x < 0.0 || x >= (wide - 1) as f64 || y < 0.0 || y >= (tall - 1) as f64 {
                continue;
            }
            let at = y as usize * wide + x as usize;
            let (right, under) = (x.fract() as f32, y.fract() as f32);
            density[at] += (1.0 - right) * (1.0 - under);
            density[at + 1] += right * (1.0 - under);
            density[at + wide] += (1.0 - right) * under;
            density[at + wide + 1] += right * under;
        }
    }
    density
}

/// The water seen from under it.
pub fn surface(page: &Page, inks: &Inks, source: f64) -> Sheet {
    let (wide, tall) = (page.w as usize + 96, 132);
    let mut pixels = Vec::with_capacity(wide * tall * 4);
    for (nth, light) in density(wide, tall).into_iter().enumerate() {
        let (x, y, v) = ((nth % wide) as f64 - 48.0, (nth / wide) as f64, f64::from(light));
        let light = 0.21 + 0.79 * exp(-square((x - source + y * 0.5) / (page.w * 0.25)));
        let alpha = some(v * 0.051 - 0.08) * light * (1.0 - y / tall as f64).powf(2.4);
        let white = if page.dark { (v - 4.0) * 0.033 } else { v * 0.015 };
        pixels.extend(mix(inks.blue, inks.white, white));
        pixels.push((255.0 * alpha * if page.dark { 0.96 } else { 0.92 }).round() as u8);
    }
    Sheet::of(wide, tall, pixels)
}

pub fn beams(page: &Page, inks: &Inks, source: f64, chance: &mut Chance) -> Sheet {
    let (spread, strong, lean) = if page.phone { (208.0, 135.0, 0.28) } else { (453.0, 277.0, -0.49) };
    sheet(page.w + 160.0, 364.0, |pen| {
        for i in 0..64 {
            let offset = (chance.next() + chance.next() - 1.0) * spread;
            let wide = 3.0 + chance.next().powi(3) * 75.0;
            let ink = match (page.dark, i % 4) {
                (true, 0) => inks.white,
                (true, _) => inks.sky,
                (false, _) => inks.blue,
            };
            pen.save();
            pen.bend([1.0, 0.0, lean + offset * 0.0012, 1.0, source + offset + 80.0, -8.0]);
            let size = [wide, 150.0 + chance.next() * 249.0];
            let alpha = (0.037 + 0.083 * chance.next()) * exp(-square(offset / strong));
            haze(pen, [0.0, 0.0], size, ink, alpha, 0.0);
            pen.restore();
        }
    })
}

pub fn sea(page: &Page, inks: &Inks, source: f64, chance: &mut Chance) -> Sheet {
    let Page { w, h, paper, ink, dark, phone, .. } = *page;
    let Inks { blue, ice, sky, midnight, .. } = *inks;
    let of = |night: f64, day: f64| if dark { night } else { day };
    sheet(w, h, |pen| {
        let stops = [
            (0.0, blue, of(0.27, 0.24)),
            (0.14, blue, 0.078),
            (0.3, paper, 0.0),
            (0.57, paper, 0.0),
            (0.83, blue, of(0.09, 0.11)),
            (1.0, blue, of(0.29, 0.26)),
        ];
        pen.rect(&linear([0.0, 0.0], [0.0, h], &stops), 0.0, 0.0, w, h);
        let (first, second) = if phone { ([225.0, 194.0], 160.0) } else { ([496.0, 244.0], 281.0) };
        for (at, size, ink, alpha) in [
            ([source, 0.0], first, blue, of(0.43, 0.22)),
            ([source, -24.0], [second, 112.0], ice, of(0.37, 0.69)),
            ([w * 0.1, h], [w * 0.52, 206.0], blue, of(0.17, 0.16)),
            ([w * 0.32, h - 66.0], [w * 0.31, 133.0], blue, of(0.17, 0.11)),
            ([w * 0.34, h - 71.0], [w * 0.21, 47.0], ice, of(0.057, 0.19)),
            ([w * 0.96, h * 0.82], [w * 0.32, 261.0], blue, 0.116),
        ] {
            haze(pen, at, size, ink, alpha, 0.0);
        }
        // What lies on the sand, far away.
        for i in count(3) {
            pen.start(0.0, h);
            for x in count(((w + 10.0) / 7.0) as usize + 1).map(|nth| nth * 7.0) {
                let edge = 48.0 * (1.0 - x * 2.0 / w).abs().powi(3);
                pen.to(x, h - 41.0 + 18.0 * i + 19.0 * sin(x * 0.016 + i) + 5.0 * cos(x * 0.075 - i) - edge);
            }
            pen.to(w, h);
            pen.close();
            pen.fill(&paint(if dark { midnight } else { blue }, of(0.42, 0.073)));
        }
        for i in 0..if phone { 350 } else { 900 } {
            let (x, y) = (w * chance.next(), h * chance.next());
            let f = some((y / h - 0.45).abs() * 2.2);
            let radius = 0.16 + 0.72 * chance.next();
            pen.disk(x, y, radius, if i % 4 == 0 { blue } else { ink }, f * f * (0.05 + 0.28 * chance.next()));
        }
        for _ in 0..50 {
            let at = [chance.next() * w, h - 10.0 - chance.next() * 49.0];
            let size = [chance.next() * 69.0, chance.next() * 2.2];
            haze(pen, at, size, sky, chance.next() * 0.16, 0.0);
        }
    })
}

/// Long blades whose ends curl.
pub fn grass(page: &Page, inks: &Inks, [wide, tall]: [f64; 2], near: bool, chance: &mut Chance) -> Sheet {
    sheet(wide, tall, |pen| {
        pen.shift(0.0, tall);
        for _ in 0..if near { 15 } else { 31 } {
            let root = wide * (chance.next() * 0.76 - 0.08);
            let long = tall * (0.26 + 0.73 * chance.next()) * (1.0 - 0.82 * root / wide);
            let ex = long * (chance.next() - 0.37) * 0.87;
            let bend = long * (chance.next() - 0.47) * 0.62;
            let thick = (0.5 + chance.next()) * long * if near { 0.061 } else { 0.043 };
            let side = if chance.next() < 0.52 { -1.0 } else { 1.0 };
            pen.save_at(root, 6.0, 0.0, 1.0, 1.0);
            blade(pen, page, inks, &Blade { long, ex, bend, thick, side, near }, chance);
            pen.restore();
        }
    })
}

struct Blade {
    long: f64,
    ex: f64,
    bend: f64,
    thick: f64,
    side: f64,
    near: bool,
}

impl Blade {
    /// The end of it, across.
    fn tip(&self) -> f64 {
        self.ex + 0.28 * self.bend
    }

    /// So far along it, and so far from its middle.
    fn point(&self, u: f64, off: f64) -> [f64; 2] {
        let (v, off) = (1.0 - u, off * sin(PI * u).max(0.0).powf(0.78) * self.thick);
        let (one, two, three) = (3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
        [
            one * (self.ex * 0.65 + self.bend)
                + two * (self.ex - self.bend)
                + three * self.tip()
                + off * (1.0 + 0.28 * cos(u * 9.0)),
            -self.long * (one * 0.54 + two * 0.7 + three) + off * 0.48 * sin(u * 6.0),
        ]
    }

    /// Begins a path along it, and back along the other side when there is one.
    fn path(&self, pen: &mut Pen, left: f64, right: Option<f64>) {
        pen.start(0.0, 0.0);
        let mut to = |nth: f64, off: f64| {
            let [x, y] = self.point(nth / 30.0, off);
            pen.to(x, y);
        };
        count(31).skip(1).for_each(|nth| to(nth, left));
        if let Some(right) = right {
            count(30).rev().for_each(|nth| to(nth, right));
            pen.close();
        }
    }
}

fn blade(pen: &mut Pen, page: &Page, inks: &Inks, of: &Blade, chance: &mut Chance) {
    let Inks { black, blue, ice, sky, deep, midnight, .. } = *inks;
    let along = |stops: &[_]| linear([0.0, 0.0], [of.tip(), -of.long], stops);
    let alpha = if of.near { 0.92 } else { 0.48 };
    let [root, stem, high] = if page.dark { [black, midnight, deep] } else { [deep, blue, sky] };
    of.path(pen, -1.0, Some(1.0));
    pen.fill(&along(&[(0.0, root, alpha), (0.44, stem, alpha), (0.78, high, alpha * 0.86), (1.0, blue, alpha * 0.7)]));
    of.path(pen, of.side, Some(-0.11 * of.side));
    let lit = if of.near { 0.21 } else { 0.07 };
    pen.fill(&along(&[(0.0, blue, 0.06), (0.4, blue, 0.27), (0.6, ice, lit), (0.73, blue, 0.15), (1.0, ice, 0.29)]));
    of.path(pen, -of.side, None);
    pen.line(&along(&[(0.0, sky, 0.0), (0.7, blue, if of.near { 0.55 } else { 0.21 }), (1.0, ice, 0.55)]), 1.25);
    if of.near {
        of.path(pen, 0.07, None);
        pen.line(&paint(sky, 0.36), 0.79);
        for _ in 0..8 {
            let at = of.point(chance.next(), chance.next() * 1.6 - 0.8);
            oval(pen, at, [0.54, chance.next() * 1.6], ice, chance.next() * 0.53, 0.0);
        }
    }
}

pub fn bubble(inks: &Inks) -> Sheet {
    let Inks { white, blue, ice, midnight, .. } = *inks;
    sheet(144.0, 144.0, |pen| {
        pen.shift(72.0, 72.0);
        haze(pen, [0.0, 2.0], [70.0, 69.0], blue, 0.2, 0.0);
        let stops = [
            (0.0, blue, 0.012),
            (0.52, blue, 0.05),
            (0.73, blue, 0.16),
            (0.8, midnight, 0.32),
            (0.87, blue, 0.57),
            (0.94, ice, 0.89),
            (1.0, white, 0.84),
        ];
        pen.circle(0.0, 0.0, 49.0);
        pen.fill(&radial([-3.0, -6.0, 0.0], [-3.0, -6.0, 57.0], &stops));
        let edge = [(0.0, white, 1.0), (0.23, ice, 0.8), (0.54, blue, 0.54), (0.8, ice, 1.0), (1.0, white, 1.0)];
        pen.line(&linear([-11.0, -49.0], [17.0, 49.0], &edge), 2.3);
        path(pen, "M-41-9C-36-43 1-54 27-32C0-38-22-23-41-9");
        let shine = [(0.0, white, 0.95), (0.42, white, 0.49), (1.0, white, 0.05)];
        pen.fill(&linear([-12.0, -43.0], [-3.0, -10.0], &shine));
        path(pen, "M-35 21Q0 57 37 15Q23 48-11 43Q-28 39-35 21");
        pen.fill(&paint(ice, 0.59));
        haze(pen, [-16.0, -29.0], [27.0, 17.0], white, 0.6, -0.6);
        for (at, size, ink, alpha, angle) in [
            ([-20.0, -30.0], [13.0, 5.7], white, 0.99, -0.6),
            ([-34.0, -16.0], [3.8, 5.4], white, 0.95, 0.39),
            ([23.0, 32.0], [8.0, 2.6], white, 0.86, -0.65),
            ([38.0, -9.0], [2.1, 6.6], ice, 0.79, -0.28),
            ([8.0, -33.0], [3.7, 2.8], ice, 0.75, 0.0),
        ] {
            oval(pen, at, size, ink, alpha, angle);
        }
        path(pen, "M-45 0Q-44 27-17 40Q-38 34-45 0");
        pen.fill(&paint(white, 0.88));
        inks.jewel(pen, -26.0, -35.0, 7.0, 0.98);
    })
}
