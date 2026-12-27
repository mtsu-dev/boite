//! Fish with long fins under a water that bends the light. They turn to the pointer, and bubbles go around it.

mod body;
mod fin;
mod fish;
mod inks;
mod water;

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, linear, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, exp, sin, some, square, wrap},
};
use fish::Fish;
use inks::{Inks, path};
use std::f64::consts::TAU;

/// Where each bubble is, and how large.
const TALL: [[f64; 3]; 11] = [
    [55.0, 144.0, 14.0],
    [39.0, 78.0, 5.0],
    [64.0, 104.0, 3.2],
    [32.0, 172.0, 4.0],
    [351.0, 210.0, 8.0],
    [370.0, 289.0, 4.0],
    [289.0, 477.0, 6.0],
    [330.0, 514.0, 13.0],
    [307.0, 443.0, 2.5],
    [47.0, 542.0, 4.0],
    [73.0, 607.0, 7.0],
];
const WIDE: [[f64; 3]; 23] = [
    [112.0, 422.0, 21.0],
    [78.0, 462.0, 7.0],
    [84.0, 391.0, 3.5],
    [124.0, 344.0, 6.0],
    [396.0, 87.0, 9.0],
    [434.0, 59.0, 3.0],
    [459.0, 144.0, 6.0],
    [412.0, 119.0, 4.0],
    [599.0, 623.0, 21.0],
    [622.0, 565.0, 8.0],
    [627.0, 591.0, 4.0],
    [565.0, 667.0, 6.0],
    [576.0, 652.0, 3.0],
    [1085.0, 370.0, 22.0],
    [1046.0, 266.0, 6.0],
    [1112.0, 424.0, 5.0],
    [1071.0, 323.0, 3.0],
    [1013.0, 156.0, 12.0],
    [1065.0, 103.0, 4.0],
    [281.0, 585.0, 8.0],
    [247.0, 516.0, 4.0],
    [322.0, 721.0, 3.0],
    [169.0, 612.0, 4.0],
];
/// A small fish far away.
const FRY: &str =
    "M1 0C19-24 42-26 76-6Q92 1 124-21Q108-3 127 17Q99 7 80 5C42 13 27 30 1 0M33-14Q56-30 75-5M46 10Q66 19 75 4";

pub struct Aqua {
    page: Page,
    inks: Inks,
    fish: Fish,
    surface: Sheet,
    beams: Sheet,
    sea: Sheet,
    plants: [Sheet; 4],
    bubble: Sheet,
    fry: Sheet,
    /// Where the small ones are, how large, and their time.
    far: Vec<[f64; 4]>,
    /// The time of each bubble.
    times: Vec<f64>,
    dust: Vec<[f64; 4]>,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { w, h, dark, phone, .. } = *page;
    let (inks, mut chance) = (Inks::new(page), Chance(38127));
    let chance = &mut chance;
    let source = if phone { w * 0.33 } else { w * 0.68 };
    let fish = Fish::new(inks, dark, chance);
    let surface = water::surface(page, &inks, source);
    let beams = water::beams(page, &inks, source, chance);
    let sea = water::sea(page, &inks, source, chance);
    let sizes = if phone {
        [[185.0, 253.0], [148.0, 232.0], [145.0, 248.0], [112.0, 249.0]]
    } else {
        [[394.0, 281.0], [330.0, 260.0], [253.0, 230.0], [234.0, 169.0]]
    };
    let mut near = true;
    let plants = sizes.map(|size| {
        near = !near;
        water::grass(page, &inks, size, near, chance)
    });
    let fry = sheet(144.0, 70.0, |pen| {
        pen.shift(5.0, 35.0);
        path(pen, FRY);
        let [back, belly] = if dark { [inks.ice, inks.sky] } else { [inks.deep; 2] };
        let stops = [(0.0, back, 1.0), (0.66, inks.blue, 1.0), (1.0, belly, 1.0)];
        pen.fill(&linear([0.0, -18.0], [0.0, 18.0], &stops));
    });
    let mut far = |i: f64| {
        let x = (i % 6.0 - 2.5) * 43.0 + chance.next() * 22.0;
        let (x, y) = match phone {
            true => (250.0 + x * 0.65, 575.0),
            false if i < 6.0 => (853.0 + x, 125.0),
            false => (387.0 + x, 664.0),
        };
        [x, y + 34.0 * sin(i * 0.88) + chance.next() * 28.0, 14.0 + chance.next() * 32.0, chance.next() * TAU]
    };
    let far = count(if phone { 5 } else { 12 }).map(&mut far).collect();
    let times = (0..if phone { TALL.len() } else { WIDE.len() }).map(|_| chance.next() * TAU).collect();
    let mut mote = || {
        let [x, y, radius, q] = std::array::from_fn(|_| chance.next());
        [x * w, y * h, radius.powi(3) * 1.63 + 0.37, q * TAU]
    };
    let dust = (0..if phone { 55 } else { 159 }).map(|_| mote()).collect();
    let bubble = water::bubble(&inks);
    Box::new(Aqua { page: *page, inks, fish, surface, beams, sea, plants, bubble, fry, far, times, dust })
}

impl Scene for Aqua {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        pen.put(&self.sea, 0.0, 0.0);
        let (to, power) = fish::called(p);
        let moved = [p.dx * p.power, p.dy * p.power];
        self.light(pen, t, moved);
        self.grass(pen, t, moved[0]);
        self.fry(pen, t, moved);
        self.dust(pen, t, moved[0]);
        self.shoal(pen, t, to, power);
        self.bubbles(pen, t, moved[0], to, power);
        self.taps(pen, p);
        pen.alpha = 1.0;
    }
}

impl Aqua {
    fn light(&self, pen: &mut Pen, t: f64, [drift, lift]: [f64; 2]) {
        let Page { w, h, dark, .. } = self.page;
        let surface = &self.surface;
        pen.alpha = 0.88 + 0.12 * sin(0.56 * t);
        pen.put(&self.beams, -80.0 + sin(t * 0.19) * 23.0 + drift * 28.0, -11.0 + 7.0 * lift);
        pen.alpha = 0.95;
        let y = -9.0 + sin(t * 0.53) * 4.0 + 3.0 * lift;
        pen.put(surface, -48.0 + sin(t * 0.32) * 23.0 + drift * 13.0, y);
        pen.alpha = 0.34;
        pen.fit(surface, -56.0 + 17.0 * cos(t * 0.44), -32.0 + 7.0 * cos(t * 0.3), w + 118.0, 167.0);
        pen.save_at(0.0, h, 0.0, 1.0, -1.0);
        pen.alpha = if dark { 0.24 } else { 0.31 };
        pen.fit(surface, -53.0 + sin(0.22 * t) * 18.0, -6.0, w + 112.0, 77.0);
        pen.restore();
    }

    fn grass(&self, pen: &mut Pen, t: f64, drift: f64) {
        for (i, grass) in count(4).zip(&self.plants) {
            let (x, side) = if i < 2.0 { (0.0, 1.0) } else { (self.page.w, -1.0) };
            pen.save_at(x, self.page.h, 0.0, side, 1.0);
            pen.bend([1.0, 0.0, sin(t * 0.65 + i * 1.5) * 0.032 + drift * 0.056 * side, 1.0, 0.0, 0.0]);
            pen.alpha = if i % 2.0 > 0.0 { 0.91 } else { 0.69 };
            pen.put(grass, -7.0, -grass.tall());
            pen.restore();
        }
    }

    fn fry(&self, pen: &mut Pen, t: f64, [drift, lift]: [f64; 2]) {
        for (i, [x, y, size, q]) in self.far.iter().enumerate() {
            let x = x + sin(0.22 * t + q * 0.17) * 31.0 + drift * 17.0;
            let y = y + sin(0.7 * t + q) * 6.0 + lift * 9.0;
            pen.save_at(x, y, 0.0, if !self.page.phone && i < 6 { 1.0 } else { -1.0 }, 1.0);
            pen.turn(0.1 * sin(t + q) + if i < 6 { -0.13 } else { 0.08 });
            pen.alpha = 0.15 + 0.17 * square(sin(*q));
            pen.fit(&self.fry, -size / 2.0, -size / 4.0, size * (1.0 + 0.07 * sin(5.0 * t + q)), size / 2.0);
            pen.restore();
        }
    }

    fn dust(&self, pen: &mut Pen, t: f64, drift: f64) {
        let Page { h, ink, .. } = self.page;
        for &[x, y, radius, q] in &self.dust {
            let x = x + 7.0 * sin(q + 0.47 * t) + drift * 5.0;
            let y = wrap(y - (4.0 + radius * 4.0) * t, h);
            let clear = self.clear(x, y);
            if clear >= 0.05 {
                let alpha = clear * (0.29 + 0.17 * cos(q + t * 1.3));
                pen.alpha = 1.0;
                pen.disk(x, y, radius, if q < 3.0 { ink } else { self.inks.blue }, alpha);
            }
        }
        pen.alpha = 1.0;
    }

    /// How far a place is from the words, where nothing small goes.
    fn clear(&self, x: f64, y: f64) -> f64 {
        let Page { w, phone, .. } = self.page;
        let side = (x - w * 0.5).abs();
        if phone {
            let lower = some((y - 438.0) / 63.0) * some((639.0 - y) / 44.0);
            some((216.0 - y) / 63.0).max(lower).max(some((side - 172.0) / 27.0))
        } else {
            some((234.0 - y) / 63.0).max(some((y - 489.0) / 63.0)).max(some((side - 416.0) / 74.0))
        }
    }

    fn orb(&self, pen: &mut Pen, x: f64, y: f64, radius: f64, alpha: f64) {
        if alpha > 0.005 {
            let side = radius * 1.46;
            pen.alpha = some(alpha);
            pen.fit(&self.bubble, x - side, y - side, 2.0 * side, 2.0 * side);
        }
    }

    fn bubbles(&self, pen: &mut Pen, t: f64, drift: f64, to: [f64; 2], power: f64) {
        let all: &[[f64; 3]] = if self.page.phone { &TALL } else { &WIDE };
        for (&[x, y, radius], q) in all.iter().zip(&self.times) {
            let y = wrap(y + 34.0 - t * (13.0 + radius * 0.94), self.page.h + 68.0) - 34.0;
            let x = x + 11.0 * sin(0.98 * t + q) + drift * 12.0;
            let (dx, dy) = (x - to[0], y - to[1]);
            let pull = power * exp(-(dx * dx + dy * dy) / 10600.0);
            let (x, y) = (x + dx * 0.49 * pull, y + dy * 0.49 * pull);
            let radius = radius * (1.0 + 0.039 * sin(q + 1.9 * t));
            let clear = self.clear(x, y);
            self.orb(pen, x, y, radius, 0.95 * clear);
            if radius > 9.0 {
                pen.alpha = clear * (0.5 + 0.5 * cos(1.38 * t + q)).powi(3);
                self.inks.jewel(pen, x - radius * 0.55, y - radius * 0.73, radius * 0.25, 0.94);
            }
        }
    }

    fn taps(&self, pen: &mut Pen, p: &Input) {
        for tap in &p.taps {
            if tap.age < 1.1 {
                pen.alpha = square(1.0 - tap.age / 1.1) * 0.56;
                pen.circle(tap.x, tap.y, 8.0 + 73.0 * tap.age);
                pen.line(&paint(self.inks.blue, 1.0), 1.5);
            }
            for j in count(11) {
                let u = tap.age - j * 0.036;
                if u <= 0.0 || u > 3.5 {
                    continue;
                }
                let (q, far) = (j * 2.39996, (26.0 + 7.0 * (j % 5.0)) * (1.0 - exp(-u * 2.8)));
                let x = tap.x + far * cos(q) + 9.0 * sin(2.4 * u + q);
                let y = tap.y + far * sin(q) - u * (33.0 + 9.0 * (j % 7.0));
                let radius = (2.0 + (j * 7.0) % 11.0) * some(8.0 * u);
                self.orb(pen, x, y, radius, some((3.5 - u) * 0.74) * (0.4 + 0.57 * self.clear(x, y)));
            }
        }
    }
}
