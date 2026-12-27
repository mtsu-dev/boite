//! A city at night in large squares, whose parts move with the pointer as far as each is near. A train goes by.

mod bridge;
mod city;
mod draft;
mod roof;
mod shop;
mod sky;
mod towers;

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{count, sin, square, wrap},
};
use bridge::Train;
use draft::{Layer, Night, PAD, near};
use shop::Sign;
use std::f64::consts::PI;

pub struct Neon {
    of: Night,
    sky: Layer,
    stars: Vec<[f64; 3]>,
    far: Layer,
    skyline: Layer,
    towers: Layer,
    shop: Layer,
    signs: Vec<Sign>,
    bridge: Layer,
    train: Train,
    roof: Layer,
    halo: Sheet,
    headlight: Sheet,
    shine: Sheet,
    starlight: Rgb,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let (of, mut chance) = (Night::new(page), Chance(84621));
    let (sky, stars) = sky::sky(of, &mut chance);
    let far = city::far(of, &mut chance);
    let skyline = city::skyline(of, &mut chance);
    let towers = towers::towers(of, &mut chance);
    let (shop, signs) = shop::shop(of, &mut chance);
    let bridge = bridge::bridge(of, &mut chance);
    let train = bridge::train(of, &mut chance);
    let roof = roof::roof(of, &mut chance);
    let glow = |wide: f64, tall: f64, alpha: f64| {
        let stops = [(0.0, page.accent, alpha), (0.36, page.accent, alpha * 0.48), (1.0, page.accent, 0.0)];
        sheet(wide * 2.0, tall * 2.0, |pen| pen.wash([wide, tall], [wide, tall], 0.0, 0.0, &stops))
    };
    let stops = [(0.0, of.light, 0.0), (0.7, of.light, 0.12), (0.9, of.light, 0.28), (1.0, of.light, 0.0)];
    Box::new(Neon {
        of,
        sky,
        stars,
        far,
        skyline,
        towers,
        shop,
        signs,
        bridge,
        train,
        roof,
        halo: glow(16.0, 16.0, 0.55),
        headlight: glow(36.0, 5.0, 0.43),
        shine: sheet(20.0, 12.0, |pen| pen.rect(&linear([0.0, 0.0], [0.0, 12.0], &stops), 0.0, 0.0, 20.0, 12.0)),
        starlight: if page.dark { of.lamp } else { mix(page.accent, page.ink, 0.2) },
    })
}

/// How far something moves with the pointer, for how near it is.
struct Moved(f64, f64);

impl Moved {
    fn at(&self, depth: f64) -> [f64; 2] {
        [-near(self.0 * depth), -near(self.1 * depth)]
    }
}

impl Scene for Neon {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        let Page { w, dark, phone, .. } = self.of.page;
        let moved = Moved(p.dx * p.power * if phone { 0.57 } else { 1.0 }, p.dy * p.power * 0.48);
        pen.rough = true;
        self.layer(pen, &self.sky, &moved, t);
        for [x, y, phase] in &self.stars {
            let size = if dark { 6.0 } else { 3.0 };
            let alpha = 0.25 + 0.24 * sin(t * 1.35 + phase);
            self.flash(pen, [x * 2.0 + 1.0, y * 2.0 + 1.0], alpha, size, self.starlight);
        }
        let falls = wrap(t + 3.0, 14.0);
        if falls < 1.6 {
            let at = [w * 0.61 - falls * 126.0, 42.0 + falls * 38.0];
            self.trail(pen, at, 36.0, 0.31, sin(PI * falls / 1.6) * 0.71);
        }
        for tap in p.taps.iter().filter(|tap| tap.age < 1.25) {
            let at = [tap.x - 119.0 * tap.age, tap.y + 46.0 * tap.age];
            self.trail(pen, at, near(35.0 * (tap.age * 5.0).min(1.0)), 0.39, 0.9 * (1.0 - tap.age / 1.25));
        }
        for layer in [&self.far, &self.skyline, &self.towers, &self.shop] {
            self.layer(pen, layer, &moved, t);
        }
        self.signs.iter().for_each(|sign| self.sign(pen, sign, moved.at(self.shop.depth), t, p));
        self.layer(pen, &self.bridge, &moved, t);
        self.train(pen, moved.at(self.bridge.depth), t);
        self.layer(pen, &self.roof, &moved, t);
        self.tail(pen, moved.at(self.roof.depth), t);
        pen.rough = false;
    }
}

impl Neon {
    fn layer(&self, pen: &mut Pen, Layer { sheet, top, depth, lights }: &Layer, moved: &Moved, t: f64) {
        let [x, y] = moved.at(*depth);
        pen.fit(sheet, x - PAD * 2.0, y + top * 2.0, sheet.wide() * 2.0, sheet.tall() * 2.0);
        for [u, v, phase] in lights {
            let alpha = 0.1 + 0.89 * sin(t * 2.35 + phase).max(0.0).powi(6);
            self.flash(pen, [u * 2.0 + x + 1.0, v * 2.0 + y + 1.0], alpha, 12.0, self.of.lamp);
        }
    }

    fn flash(&self, pen: &mut Pen, [x, y]: [f64; 2], alpha: f64, size: f64, ink: Rgb) {
        pen.alpha = alpha;
        pen.fit(&self.halo, x - size, y - size, size * 2.0, size * 2.0);
        pen.rect(&paint(ink, 1.0), x - 1.0, y - 1.0, 2.0, 2.0);
        pen.alpha = 1.0;
    }

    /// A star that falls.
    fn trail(&self, pen: &mut Pen, [x, y]: [f64; 2], long: f64, slope: f64, alpha: f64) {
        for j in count(long as usize) {
            let ink = paint(self.starlight, alpha * square(1.0 - j / long));
            pen.rect(&ink, near(x + j * 2.0), near(y - j * 2.0 * slope), 2.0, 2.0);
        }
        self.flash(pen, [near(x) + 1.0, near(y) + 1.0], alpha, 10.0, self.starlight);
    }

    /// Brighter near the pointer, and where the page was pressed.
    fn sign(&self, pen: &mut Pen, sign: &Sign, moved: [f64; 2], t: f64, p: &Input) {
        let [x, y, wide, tall] = sign.place;
        let (left, top) = (x * 2.0 + moved[0], y * 2.0 + moved[1]);
        let close = |u: f64, v: f64| {
            (1.0 - square((u - left - wide) / 101.0) - square((v - top - tall) / (tall + 69.0))).max(0.0)
        };
        let taps = p.taps.iter().map(|tap| close(tap.x, tap.y) * (1.0 - tap.age / 1.5));
        let energy = taps.fold(p.power * close(p.x, p.y), f64::max);
        let phase = (t * 0.19 + x * 0.01).fract() * 2.0;
        if phase <= 1.0 {
            pen.alpha = 0.35 + energy * 0.55;
            pen.fit(&self.shine, left + 3.0, top + near((tall * 2.0 - 24.0) * phase), wide * 2.0 - 6.0, 24.0);
        }
        pen.alpha = 0.1 + 0.07 * sin(t * 2.2 + x) + energy * 0.63;
        pen.fit(&self.halo, left - wide, top - tall * 0.25, 4.0 * wide, 2.5 * tall);
        if !sign.lit && energy > 0.0 {
            let ink = paint(self.of.lamp, energy * 0.9);
            pen.rect(&ink, left + 2.0, top + 2.0, 2.0, tall * 2.0 - 4.0);
            pen.rect(&ink, left + wide * 2.0 - 4.0, top + 2.0, 2.0, tall * 2.0 - 4.0);
        }
        pen.alpha = 1.0;
    }

    fn train(&self, pen: &mut Pen, [dx, dy]: [f64; 2], t: f64) {
        let (Page { w, phone, .. }, train) = (self.of.page, &self.train);
        let approach = train.sheet.wide() * 2.0 + 32.0;
        let start = (w - train.long * 2.0) * 0.5;
        let gone = t * if phone { 127.0 } else { 177.0 } + start + approach;
        let x = near(gone % (w + approach + 72.0)) - approach + dx;
        let y = self.of.track * 2.0 + dy;
        pen.fit(&train.sheet, x, y - 64.0, train.sheet.wide() * 2.0, 72.0);
        let front = x + 2.0 * train.long;
        pen.fit(&self.headlight, front - 72.0, y - 7.0, 144.0, 20.0);
        pen.rect(&paint(self.of.neon, 0.6), front - 38.0, y + 1.0, 36.0, 1.0);
        pen.alpha = 0.33;
        let long = train.car * 2.0;
        for x in count(train.cars).map(|nth| x + nth * long).filter(|x| *x + long >= 0.0 && *x <= w) {
            pen.fit(&self.headlight, x, y + 1.0, long, 10.0);
        }
        pen.alpha = 1.0;
    }

    /// The tail of the cat goes over the edge.
    fn tail(&self, pen: &mut Pen, [dx, dy]: [f64; 2], t: f64) {
        let [x, y] = roof::seat(&self.of);
        let (x, y) = (x * 2.0 + dx - 9.0, y * 2.0 + dy - 4.0);
        for j in count(14) {
            let x = x - 12.0 * sin(j * 0.134) - j * 0.64 + sin(1.7 * t + j * 0.22) * j * 0.36;
            pen.rect(&paint(self.of.night, 1.0), near(x), y + (j - 4.0).max(0.0) * 2.0, 4.0, 3.0);
        }
    }
}
