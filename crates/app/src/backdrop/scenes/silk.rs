//! Two ruled surfaces that turn on the same ribs: how close their threads are, and where they shine, comes from the
//! twist of what they cross.

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, PREMIXED, Paint, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, exp, sin, square},
};
use std::f64::consts::TAU;
use vello_cpu::peniko::{BlendMode, Compose, Mix};

const EDGES: [f64; 10] = [-1.0, -0.988, -0.941, -0.872, -0.42, 0.372, 0.775, 0.91, 0.975, 0.996];

pub struct Silk {
    page: Page,
    threads: Vec<[f64; 3]>,
    fog: Sheet,
    calm: Sheet,
    ribs: Vec<[f64; 6]>,
    /// How much of the wide strands is over each pixel of one of the two.
    weave: Vec<f32>,
    tall: usize,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { w, h, paper, ink, accent, phone, .. } = *page;
    let mut chance = Chance(1134);
    let threads =
        (0..if phone { 30 } else { 47 }).map(|_| [chance.next() * 2.0 - 1.0, chance.next(), chance.next()]).collect();
    let fog = sheet(w, h, |pen| {
        pen.cloud(w * 0.16, 0.0, [w * 0.7, if phone { 225.0 } else { 255.0 }], accent, 0.108);
        pen.cloud(w * 0.84, h * 0.88, [w * 0.55, if phone { 145.0 } else { 242.0 }], accent, 0.12);
        pen.grain([w, h], [ink, paper], 902, 0.012);
    });
    let calm = sheet(w, h, |pen| {
        let (a, b) = if phone { (0.224, 0.627) } else { (0.21, 0.656) };
        let stops = [
            (0.0, paper, 0.05),
            (a - 0.063, paper, 0.0),
            (a + 0.09, paper, 0.94),
            (0.43, paper, 0.97),
            (b - 0.11, paper, 0.89),
            (b + 0.05, paper, 0.0),
            (1.0, paper, 0.015),
        ];
        pen.rect(&linear([0.0, 0.0], [0.0, h], &stops), 0.0, 0.0, w, h);
    });
    let tall = (h * 0.49).ceil() as usize;
    let ribs = vec![[0.0; 6]; if phone { 29 } else { 41 }];
    Box::new(Silk { page: *page, threads, fog, calm, ribs, weave: vec![0.0; w as usize * tall], tall })
}

impl Scene for Silk {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        pen.put(&self.fog, 0.0, 0.0);
        for side in [-1.0, 1.0] {
            for far in [1.0, 0.0] {
                self.veil(pen, t, p, side, far);
            }
        }
        pen.put(&self.calm, 0.0, 0.0);
    }
}

impl Silk {
    fn scale(&self) -> f64 {
        if self.page.phone { 0.72 } else { 1.0 }
    }

    /// How the ribs stand at that time.
    fn turn(&mut self, t: f64, p: &Input, side: f64, far: f64) {
        let Page { w, phone, .. } = self.page;
        let (scale, is_far) = (self.scale(), far > 0.0);
        let time = t * 0.23 + far * 2.9 + side * 0.66;
        let base = match (side > 0.0, phone) {
            (true, true) => 568.0,
            (true, false) => 692.0,
            (false, true) => 97.0,
            (false, false) => 85.0,
        };
        let ratio = if phone { 0.66 } else { 1.0 } * if is_far { 0.92 } else { 1.08 };
        let (last, start) = (self.ribs.len() as f64 - 1.0, if side > 0.0 { 1.0 } else { 0.0 });
        for (nth, rib) in self.ribs.iter_mut().enumerate() {
            let u = nth as f64 / last * 1.31 - 0.155;
            let (s, x) = (u * TAU, w * (start - side * u));
            let turn = 1.19 * s + 0.3 * sin(time * 1.31 + 0.8 * s) + 0.29 * time + far * 1.31 + side * 0.84;
            let dy = sin(0.91 * s - 0.73 + sin(time) * 0.88) * 69.0 + sin(s * 1.52 + 0.58 * time + far * 0.87) * 20.0;
            let y = base + side * ratio * (dy - 13.0 + (0.5 - u) * 48.0) + far * side * 20.0;
            let near = exp(-(square((p.x - x) / (w * 0.186)) + square((p.y - y) / (170.0 * scale))));
            let pull = near * p.power;
            let waves = p.taps.iter().map(|tap| {
                let d = (x - tap.x).abs() - tap.age * 175.0;
                sin(0.034 * d) * exp(-(d * d / 12400.0 + square(tap.y - y) / 58000.0 + tap.age * 1.6)) * 25.0
            });
            let wave: f64 = waves.sum();
            let spin = turn - 0.8 * pull;
            let span = (70.0 + 19.0 * sin(0.63 * s + time)) * if is_far { 0.89 } else { 1.0 };
            *rib = [
                x,
                sin(turn * 1.2 + time * 0.21) * w * 0.042,
                cos(turn) * w * 0.016,
                y + ((p.y - y) * 0.57 - 24.0 * side) * pull + wave * ratio,
                side * ratio * span * cos(spin) * 1.13,
                side * ratio * 44.0 * sin(0.84 * s + time * 0.42 + far * 1.86),
            ];
        }
    }

    /// Where a thread goes over each rib.
    fn points(&self, q: f64) -> Vec<[f64; 2]> {
        let at = |rib: &[f64; 6]| [rib[0] + q * rib[1] + q * q * rib[2], rib[3] + q * rib[4] + q * q * rib[5]];
        self.ribs.iter().map(at).collect()
    }

    fn thread(&self, pen: &mut Pen, q: f64, wide: f64, paint: &Paint, alpha: f64) {
        let points = self.points(q);
        pen.alpha = alpha;
        pen.start(points[0][0], points[0][1]);
        for two in points[1..].windows(2) {
            pen.by(two[0], [0, 1].map(|axis| (two[0][axis] + two[1][axis]) * 0.5));
        }
        let [x, y] = points[points.len() - 1];
        pen.to(x, y);
        pen.line(paint, wide);
        pen.alpha = 1.0;
    }

    /// Adds a wide strand to the weave. They all take one colour: how much they cover is all there is to add.
    fn ribbon(&mut self, q: f64, offset: f64, wide: f64, alpha: f64) {
        let points = self.points(q);
        let mut from = [points[0][0], points[0][1] - offset];
        for two in points[1..].windows(2) {
            let over = [two[0][0], two[0][1] - offset];
            let to = [(two[0][0] + two[1][0]) / 2.0, (two[0][1] + two[1][1]) / 2.0 - offset];
            let middle = [0, 1].map(|axis| (from[axis] + 2.0 * over[axis] + to[axis]) / 4.0);
            self.cover(from, middle, wide, alpha);
            self.cover(middle, to, wide, alpha);
            from = to;
        }
        let [x, y] = points[points.len() - 1];
        self.cover(from, [x, y - offset], wide, alpha);
    }

    fn cover(&mut self, from: [f64; 2], to: [f64; 2], wide: f64, alpha: f64) {
        let across = self.page.w as usize;
        let slope = (to[1] - from[1]) / (to[0] - from[0]);
        let span = wide * (1.0 + slope * slope).sqrt();
        let start = from[0].min(to[0]).round().max(0.0);
        let end = from[0].max(to[0]).round().clamp(0.0, across as f64) as usize;
        let mut top = from[1] + slope * (start + 0.5 - from[0]) - span / 2.0;
        for x in start as usize..end {
            let bottom = top + span;
            for y in top.floor().max(0.0) as usize..bottom.ceil().clamp(0.0, self.tall as f64) as usize {
                let over = 1.0_f64.min(y as f64 + 1.0 - top).min(bottom - y as f64);
                let at = &mut self.weave[y * across + x];
                *at += (1.0 - *at) * (over * alpha) as f32;
            }
            top += slope;
        }
    }

    fn veil(&mut self, pen: &mut Pen, t: f64, p: &Input, side: f64, far: f64) {
        let Page { w, h, ink, accent, .. } = self.page;
        self.turn(t, p, side, far);
        let time = t * 0.23 + far * 2.9 + side * 0.66;
        let (scale, energy) = (self.scale(), if far > 0.0 { 0.43 } else { 1.0 });
        let (strand, light) = paints(w, ink, accent, 0.48 + 0.38 * sin(0.72 * time + side));
        let offset = if side > 0.0 { h - self.tall as f64 } else { 0.0 };
        self.weave.fill(0.0);
        for nth in count(72) {
            let q = nth / 71.0 * 2.0 - 1.0;
            let shine = (0.5 + 0.5 * cos(q * 8.15 + sin(time))).powi(8);
            self.ribbon(q, offset, 4.8 * scale, energy * (0.044 + 0.106 * shine + 0.04 * q * q));
        }
        let woven = self.weave.iter().flat_map(|over| [0, 0, 0, (over * 255.0) as u8]).collect();
        let woven = Sheet::with(w as usize, self.tall, woven, PREMIXED);
        pen.apart(BlendMode::default(), |pen| {
            pen.put(&woven, 0.0, offset);
            for [q, a, b] in &self.threads {
                self.thread(pen, *q, 0.46 + a * 0.6, &paint(ink, 1.0), energy * (0.064 + b * 0.25));
            }
            pen.apart(BlendMode::new(Mix::Normal, Compose::SrcIn), |pen| {
                pen.rect(&strand, 0.0, offset, w, self.tall as f64);
            });
        });
        for q in EDGES {
            let alpha = energy * (0.17 + 0.47 * q.abs().powi(7));
            self.thread(pen, q, 3.7 * scale, &strand, alpha * 0.136);
            self.thread(pen, q, if q == -1.0 { 1.35 } else { 0.84 }, &light, alpha);
        }
    }
}

/// What the strands are of, and the light on their edges, which is brightest there.
fn paints(w: f64, ink: Rgb, accent: Rgb, crest: f64) -> (Paint, Paint) {
    let glint = mix(ink, accent, 0.54);
    let strand = [
        (0.0, accent, 0.34),
        (crest * 0.55, accent, 0.7),
        (crest, glint, 0.94),
        (crest + (1.0 - crest) * 0.45, accent, 0.73),
        (1.0, accent, 0.36),
    ];
    let light = [
        (0.0, ink, 0.18),
        ((crest - 0.13).max(0.0), accent, 0.77),
        (crest, glint, 0.98),
        ((crest + 0.16).min(1.0), accent, 0.72),
        (1.0, ink, 0.26),
    ];
    let across = |stops| linear([0.0, 0.0], [w, 0.0], stops);
    (across(&strand), across(&light))
}
