//! Beads of glass on a way that leans: how near each is says how large it is and how long its trail. The words are in
//! the middle, where none goes.

mod bead;

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, exp, sin, some, square},
};
use std::f64::consts::TAU;

const PHASES: [f64; 11] = [0.08, 0.55, 0.91, 1.39, 1.95, 2.95, 3.8, 4.27, 4.65, 5.25, 5.88];
const SIZES: [f64; 11] = [15.0, 20.0, 11.0, 43.0, 20.0, 14.0, 24.0, 12.0, 16.0, 30.0, 9.0];
/// Of how many points a trail is.
const LONG: usize = 32;

/// Where a bead is or was, how large it seems and how near it is.
type Place = [f64; 4];

pub struct Echoes {
    page: Page,
    ice: Rgb,
    frost: Rgb,
    halo: Sheet,
    mist: Sheet,
    glass: Sheet,
    shade: Sheet,
    dust: Vec<[f64; 5]>,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { w, h, paper, ink, accent, dark, phone } = *page;
    let ice = if dark { mix(ink, accent, 0.07) } else { paper };
    let frost = mix(ice, accent, 0.35);
    let halo = sheet(242.0, 242.0, |pen| {
        for (size, ink, alpha) in [(120.0, accent, 0.24), (85.0, accent, 0.51), (50.0, accent, 0.75), (25.0, ice, 0.65)]
        {
            pen.cloud(121.0, 121.0, [size; 2], ink, alpha);
        }
    });
    let mut chance = Chance(1379);
    let shade = sheet(w, h, |pen| {
        let (y, size) = if phone { (328.0, [249.0, 194.0]) } else { (379.0, [550.0, 213.0]) };
        // Its end is a little out of the oval.
        let stops = [(0.0, paper, 0.99), (0.56, paper, 0.98), (0.75, paper, 0.73), (0.99, paper, 0.0)];
        pen.wash([w * 0.5, y], size.map(|size| size * 1.1), 0.0, 0.0, &stops);
        pen.grain([w, h], [ink, paper], 730, 0.02);
    });
    Box::new(Echoes {
        page: *page,
        ice,
        frost,
        halo,
        mist: mist(page),
        glass: bead::glass(page, ice, frost),
        shade,
        dust: (0..if phone { 35 } else { 100 }).map(|_| std::array::from_fn(|_| chance.next())).collect(),
    })
}

fn mist(page: &Page) -> Sheet {
    let Page { w, h, ink, accent, dark, .. } = *page;
    let mut chance = Chance(3321);
    sheet(w, h, |pen| {
        pen.cloud(w * 0.1, h * 0.11, [w * 0.88, h * 0.62], accent, if dark { 0.21 } else { 0.12 });
        pen.cloud(w * 0.92, h * 0.94, [0.8 * w, h * 0.63], accent, if dark { 0.17 } else { 0.14 });
        pen.save_at(w * 0.57, -18.0, 0.38, 1.0, 1.0);
        for _ in 0..38 {
            let x = chance.next() * w * 1.52 - w * 0.76;
            let size = [chance.next().powi(3) * 80.0 + 12.0, 100.0 + chance.next() * 460.0];
            pen.cloud(x, 0.0, size, accent, chance.next() * 0.057);
        }
        pen.restore();
        for _ in 0..620 {
            let (x, y) = (w * chance.next(), h * chance.next());
            if chance.next() < 0.1 {
                pen.cloud(x, y, [9.0; 2], accent, 0.22 * chance.next());
            }
            pen.disk(x, y, chance.next().powi(3) * 1.02 + 0.31, ink, chance.next() * 0.22);
        }
    })
}

/// How it all goes around at that time.
struct Way {
    t: f64,
    yaw: f64,
    lean: f64,
    spin: f64,
}

impl Scene for Echoes {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        let accent = self.page.accent;
        pen.put(&self.mist, 0.0, 0.0);
        let way = Way {
            t,
            yaw: 0.24 * sin(t * 0.4) + 0.47 * p.power * p.dx,
            lean: 0.06 * cos(t * 0.27) + 0.14 * p.power * p.dy,
            spin: t * 0.44 + 0.15 * sin(t * 0.66),
        };
        let trail = |nth: usize| {
            let a = PHASES[nth] + way.spin + 0.15 * sin(t * 0.63 + 0.51 * nth as f64);
            count(LONG).map(|back| self.point(&way, a - back * 0.017, nth as f64, p)).collect::<Vec<_>>()
        };
        let trails: Vec<_> = (0..PHASES.len()).map(trail).collect();
        for (trail, size) in trails.iter().zip(SIZES) {
            self.trail(pen, trail, size * trail[0][2]);
        }
        self.dust(pen, &way);
        let mut heads: Vec<_> = trails.iter().map(|trail| trail[0]).enumerate().collect();
        heads.sort_by(|one, other| one.1[3].total_cmp(&other.1[3]));
        for (nth, place) in heads {
            self.bead(pen, t, nth, place);
        }
        for tap in p.taps.iter().filter(|tap| tap.age < 1.46) {
            let left = (1.0 - tap.age / 1.46).powi(3);
            pen.circle(tap.x, tap.y, tap.age * self.scale() * 490.0);
            pen.line(&paint(accent, 0.56 * left), 2.0);
            pen.line(&paint(accent, 0.105 * left), 13.0);
        }
        pen.put(&self.shade, 0.0, 0.0);
    }
}

impl Echoes {
    fn scale(&self) -> f64 {
        if self.page.phone { 0.72 } else { 1.0 }
    }

    /// How wide and how tall the way is, and where its middle is.
    fn size(&self) -> [f64; 3] {
        if self.page.phone { [187.0, 250.0, 322.0] } else { [500.0, 276.0, 360.0] }
    }

    fn point(&self, way: &Way, a: f64, nth: f64, p: &Input) -> Place {
        let (Page { w, phone, .. }, [arc, rise, middle], scale, t) = (self.page, self.size(), self.scale(), way.t);
        let theta = a * 2.0 + t * 0.38 + nth * 0.12;
        let depth = sin(a + 0.23) + 0.27 * cos(theta);
        let rho = 1.0 + 0.101 * sin(theta + 0.31 * nth) + 0.11 * sin(t * 0.19) * sin(3.0 * a + 0.18 * t);
        let near = 1.0 + 0.06 * depth;
        let dx = cos(a) * arc * rho;
        let dy = sin(a) * rise + if phone { 22.0 } else { 47.0 } * cos(theta + 1.3);
        let mut x = w * 0.5 + dx * near + dy * way.yaw * 0.2;
        let mut y = middle + dy * near + dx * way.lean;
        let far = square(p.x - x) + square(p.y - y);
        let magnet = exp(-far / if phone { 17046.0 } else { 40800.0 }) * p.power * 0.79;
        x += (p.x - x) * magnet;
        y += (p.y - y) * magnet;
        let mut force = 0.0;
        for tap in &p.taps {
            let (u, v) = (x - tap.x, y - tap.y);
            let d = u.hypot(v) + 1.0;
            let since = tap.age - d / (490.0 * scale);
            if since > 0.0 {
                let energy = sin(5.5 * since) * exp(-2.44 * since - d / (w * 1.45));
                x += (u / d * 102.0 - v / d * 78.0) * scale * energy;
                y += (v / d * 102.0 + u / d * 78.0) * scale * energy;
                force += energy.abs();
            }
        }
        [x, y, (1.0 + depth * 0.26 + magnet * 0.22 + force * 0.44) * scale, depth]
    }

    fn trail(&self, pen: &mut Pen, trail: &[Place], size: f64) {
        let Page { accent, dark, .. } = self.page;
        // The halos are apart from each other, so that a pale trail does not gather what each rounds away.
        for nth in (1..trail.len()).rev().step_by(5) {
            let [x, y, ..] = trail[nth];
            let energy = (1.0 - nth as f64 / trail.len() as f64).powf(1.54);
            let radius = (0.57 + energy) * size * 3.0;
            pen.alpha = 1.0 - (1.0 - energy * if dark { 0.36 } else { 0.22 }).powf(2.5);
            pen.fit(&self.halo, x - radius, y - radius, radius * 2.0, radius * 2.0);
        }
        pen.alpha = 1.0;
        for (wide, ink, alpha) in [(size * 0.65, accent, 0.54), (size * 0.11 + 0.9, self.frost, 0.66)] {
            let last = trail.len() - 1;
            pen.begin();
            for (sign, nth) in (0..=last).map(|nth| (1.0, nth)).chain((0..=last).rev().map(|nth| (-1.0, nth))) {
                let (before, after) = (trail[nth.saturating_sub(1)], trail[(nth + 1).min(last)]);
                let (dx, dy) = (after[0] - before[0], after[1] - before[1]);
                let d = sign * wide * (1.0 - nth as f64 / trail.len() as f64) / dx.hypot(dy).max(1.0);
                pen.to(trail[nth][0] - dy * d, trail[nth][1] + dx * d);
            }
            pen.close();
            let stops = [(0.0, ink, alpha), (0.6, ink, alpha * 0.41), (1.0, ink, 0.0)];
            pen.fill(&linear([trail[0][0], trail[0][1]], [trail[last][0], trail[last][1]], &stops));
        }
    }

    fn dust(&self, pen: &mut Pen, way: &Way) {
        let (Page { w, ink, accent, .. }, [arc, rise, middle], scale) = (self.page, self.size(), self.scale());
        for [a, b, v, n, q] in &self.dust {
            let f = way.spin * (0.47 + q * 0.5) + a * TAU;
            let dx = cos(f) * (arc + 160.0 * (v - 0.5) * scale);
            let rise = rise + 173.0 * (n - 0.5) * scale;
            let y = middle + sin(f) * rise + dx * way.lean + 21.0 * cos(way.t * 0.24 + q * 7.0);
            let size = (1.34 + 0.87 * sin(way.t * 1.75 + q * 17.0)) * b * scale;
            pen.disk(w / 2.0 + dx, y, 0.36 + size, if *n > 0.6 { accent } else { ink }, 0.6);
            if *n > 0.7 {
                pen.cloud(w / 2.0 + dx, y, [10.0; 2], accent, 0.52 * b);
            }
        }
    }

    fn bead(&self, pen: &mut Pen, t: f64, nth: usize, [x, y, near, depth]: Place) {
        let radius = SIZES[nth] * near;
        let around = radius * (3.46 + 0.33 * sin(0.89 * t + nth as f64));
        pen.alpha = 0.9 + 0.08 * depth;
        pen.fit(&self.halo, x - around, y - around, 2.0 * around, 2.0 * around);
        pen.fit(&self.glass, x - radius, y - radius, 2.0 * radius, 2.0 * radius);
        let flare = 0.5 + 0.5 * cos(0.7 * t + nth as f64 * 1.7);
        if radius > 14.0 {
            let (x, y, seen) = (x - 0.17 * radius, y - 0.25 * radius, flare * some((radius - 14.0) / 6.0));
            pen.cloud(x, y, [3.7 * radius, 1.3], self.ice, 0.36 * seen);
            pen.cloud(x, y, [3.1, 1.3 * radius], self.ice, 0.31 * seen);
        }
        pen.alpha = 1.0;
    }
}
