//! The path across the park: its stones, in bows from one kerb to the other.

use super::Inks;
use crate::backdrop::{
    Page,
    hue::{Chance, Rgb, linear, paint},
    pen::Pen,
    sums::{count, sin, square},
};

/// Places that are one point from each other along it, and the way across at each.
pub struct Way {
    places: Vec<[f64; 4]>,
    /// Where it comes on the page, and where it goes from it.
    pub from: f64,
    pub to: f64,
    /// How far the stones are from its middle, then the kerbs.
    pub half: f64,
    pub edge: f64,
}

impl Way {
    pub fn new(phone: bool, unit: f64) -> Self {
        let path = |u: f64| {
            if phone {
                [172.0 + 0.61 * u - 64.0 * sin(u / 110.0), 318.0 - u]
            } else {
                [585.0 + u, 376.0 - 0.55 * u + 112.0 * sin(u / 175.0)]
            }
        };
        let (mut places, mut distance, [mut px, mut py]) = (Vec::new(), 0.0, path(-1000.0));
        for u in count(2000).map(|u| u - 999.0) {
            let [x, y] = path(u);
            let (dx, dy) = (x - px, y - py);
            let d = dx.hypot(dy);
            while (places.len() as f64) < distance + d {
                let share = (places.len() as f64 - distance) / d;
                places.push([px + dx * share, py + dy * share, -dy / d, dx / d]);
            }
            distance += d;
            [px, py] = [x, y];
        }
        let from = distance * 0.5 - if phone { 570.0 } else { 925.0 };
        let half = if phone { 103.0 } else { 191.0 };
        Self { places, from, to: distance - from, half, edge: half + unit * 33.0 }
    }

    /// So far along it, and so far from its middle.
    pub fn at(&self, s: f64, q: f64) -> [f64; 2] {
        let [x, y, nx, ny] = self.places[(s as usize).min(self.places.len() - 1)];
        let rest = s.fract();
        [x + nx * q + ny * rest, y + ny * q - nx * rest]
    }

    fn ribbon(&self, pen: &mut Pen, half: f64, ink: Rgb, alpha: f64) {
        let steps = count(((self.to - self.from) / 3.0) as usize + 1);
        pen.begin();
        for [x, y] in steps
            .clone()
            .map(|nth| self.at(self.from + nth * 3.0, -half))
            .chain(steps.map(|nth| self.at(self.to - nth * 3.0, half)))
        {
            pen.to(x, y);
        }
        pen.close();
        pen.fill(&paint(ink, alpha));
    }

    pub fn draw(&self, pen: &mut Pen, page: &Page, inks: &Inks, chance: &mut Chance) {
        let (unit, half) = (inks.unit, self.half);
        self.ribbon(pen, self.edge + 3.0, inks.shadow, 0.54);
        self.ribbon(pen, self.edge, inks.tone(if page.dark { 0.026 } else { 0.34 }, 0.23), 1.0);
        let mut mason = Mason { pen, page, inks, chance };
        let arch = |s: f64, q: f64| self.at(s + unit * 80.0 * (1.0 - square(q / half)), q);
        let (mut s, mut is_odd) = (self.from, false);
        while s < self.to {
            let next = s + unit * mason.chance.within(23.0, 31.0);
            let mut q = -half;
            while q < half {
                let first = if q == -half && is_odd { 0.5 } else { 1.0 };
                let mut to = q + mason.chance.within(38.0, 54.0) * unit * first;
                if to > half - unit * 20.0 {
                    to = half;
                }
                mason.stone(&arch, [s, next, q, to], 0.178);
                q = to;
            }
            (s, is_odd) = (next, !is_odd);
        }
        for side in [-1.0, 1.0] {
            for (off, wide, long, light) in [(0.0, 12.0, 15.0, 0.11), (13.0, 20.0, 52.0, 0.29)] {
                let q = side * (half + off * unit);
                let to = q + side * wide * unit;
                let mut s = self.from;
                while s < self.to {
                    let next = s + long * unit * mason.chance.within(0.84, 1.19);
                    mason.stone(&|s, q| self.at(s, q), [s, next, q.min(to), q.max(to)], light);
                    s = next;
                }
            }
        }
    }
}

struct Mason<'a> {
    pen: &'a mut Pen,
    page: &'a Page,
    inks: &'a Inks,
    chance: &'a mut Chance,
}

impl Mason<'_> {
    /// One with chipped corners, and an edge that takes the light.
    fn stone(&mut self, map: &dyn Fn(f64, f64) -> [f64; 2], [s0, s1, q0, q1]: [f64; 4], light: f64) {
        let Self { pen, page, inks, chance } = self;
        let unit = inks.unit;
        let [cx, cy] = map((s0 + s1) * 0.5, (q0 + q1) * 0.5);
        if cx < -65.0 || cx > page.w + 65.0 || cy < -65.0 || cy > page.h + 65.0 {
            return;
        }
        let gap = unit * 0.77;
        let corners = [[s0 + gap, q0 + gap], [s1 - gap, q0 + gap], [s1 - gap, q1 - gap], [s0 + gap, q1 - gap]];
        let corners = corners.map(|[s, q]| {
            let [x, y] = map(s, q);
            [x + chance.within(-0.55, 0.55) * unit, y + chance.within(-0.55, 0.55) * unit]
        });
        let mut cut = Vec::with_capacity(12);
        for nth in 0..4 {
            let ([x, y], [to_x, to_y]) = (corners[nth], corners[(nth + 1) % 4]);
            let (dx, dy) = (to_x - x, to_y - y);
            let d = dx.hypot(dy);
            let a = (unit * chance.within(1.0, 4.0) / d).min(0.18);
            let b = (unit * chance.within(1.0, 3.0) / d).min(0.16);
            let n = chance.within(0.25, 0.72);
            cut.push([x + dx * a, y + dy * a]);
            cut.push([x + dx * n + chance.within(-0.63, 0.63), y + dy * n + chance.within(-0.63, 0.63)]);
            cut.push([to_x - dx * b, to_y - dy * b]);
        }
        let hue = chance.within(0.18, 0.66);
        let light = light + chance.within(-0.044, 0.051);
        let [first, last] = if page.dark { [0.039, -0.045] } else { [-0.052, 0.045] };
        let face = linear(
            [cx - 9.0, cy - 14.0],
            [cx + 8.0, cy + 18.0],
            &[
                (0.0, inks.tone(light + first, hue), 1.0),
                (0.44, inks.tone(light, hue), 1.0),
                (1.0, inks.tone(light + last, hue), 1.0),
            ],
        );
        pen.lines(&cut);
        pen.close();
        pen.fill(&face);
        pen.save();
        pen.clip();
        for nth in 0..11 {
            let at = [cx + chance.within(-24.0, 24.0) * unit, cy + chance.within(-18.0, 18.0) * unit];
            let size = [chance.within(0.4, 6.0) * unit, chance.within(0.3, 1.7) * unit];
            pen.egg(at, size, chance.within(-1.0, 0.4));
            pen.fill(&if nth % 3 > 0 { paint(inks.shadow, 0.093) } else { paint(inks.light, 0.042) });
        }
        pen.restore();
        for (nth, &[x, y]) in cut.iter().enumerate() {
            let [to_x, to_y] = cut[(nth + 1) % cut.len()];
            let is_lit = (to_y - y) * 0.62 - (to_x - x) < 0.0;
            let ink = if is_lit { paint(inks.light, chance.within(0.07, 0.22)) } else { paint(inks.shadow, 0.38) };
            pen.lines(&[[x, y], [to_x, to_y]]);
            pen.line(&ink, unit * chance.within(0.8, 2.2));
        }
    }
}
