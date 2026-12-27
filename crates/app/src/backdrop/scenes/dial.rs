//! A chart of the sky that moves: the dark side of each moon is always away from the middle, even when its way leans
//! to the pointer.

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, Rgb, mix, paint, radial},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, sin, square},
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// How wide and tall the way of each moon is, how it leans, where it begins, how fast it goes, and the moon.
const TRACKS: [[f64; 6]; 3] = [
    [531.0, 241.0, -0.49, 3.98, 0.166, 13.0],
    [464.0, 295.0, 0.38, -1.02, -0.122, 27.0],
    [354.0, 347.0, 0.0, 1.89, 0.12, 7.0],
];

pub struct Dial {
    page: Page,
    /// Between the ink and the accent.
    minor: Rgb,
    sky: Sheet,
    small: Sheet,
    large: Sheet,
    rim: Sheet,
}

fn middle(page: &Page) -> [f64; 2] {
    [page.w / 2.0, if page.phone { 321.0 } else { 367.0 }]
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { paper, ink, accent, .. } = *page;
    let minor = mix(accent, ink, 0.45);
    let rim = sheet(502.0, 502.0, |pen| {
        pen.shift(251.0, 251.0);
        let stops =
            [(0.0, paper, 0.99), (0.42, paper, 0.94), (0.49, accent, 0.32), (0.56, accent, 0.085), (1.0, accent, 0.0)];
        pen.rect(&radial([0.0, 0.0, 173.0], [0.0, 0.0, 250.0], &stops), -251.0, -251.0, 502.0, 502.0);
        pen.disk(0.0, 0.0, 208.0, paper, 1.0);
        pen.circle(0.0, 0.0, 208.0);
        pen.line(&paint(accent, 0.67), 1.3);
    });
    Box::new(Dial {
        page: *page,
        minor,
        sky: sky(page),
        small: gear(page, minor, 234.0, [216, 6], 1.0),
        large: gear(page, minor, 314.0, [324, 9], 0.84),
        rim,
    })
}

fn sky(page: &Page) -> Sheet {
    let Page { w, h, ink, accent, phone, .. } = *page;
    let mut chance = Chance(179);
    let ([cx, cy], k) = (middle(page), if phone { 0.75 } else { 1.0 });
    sheet(w, h, |pen| {
        pen.cloud(cx, cy, [520.0 * k, 473.0], accent, 0.085);
        for nth in 0..if phone { 295 } else { 685 } {
            let (x, y) = (chance.next() * w, chance.next() * h);
            if square((x - cx) / (w * 0.39)) + square((y - cy) / 167.0) < 1.0 {
                continue;
            }
            if nth % 29 == 0 {
                let ink = paint(accent, 0.24 + chance.next() * 0.4);
                pen.rect(&ink, x - 1.0, y - 1.0, 2.0, 2.0);
                pen.rect(&ink, x - 4.0, y - 0.5, 8.0, 1.0);
                pen.rect(&ink, x - 0.5, y - 4.0, 1.0, 8.0);
            } else {
                let radius = 0.36 + chance.next() * 0.85;
                pen.disk(x, y, radius, if nth % 7 == 0 { accent } else { ink }, 0.08 + chance.next() * 0.38);
            }
        }
        for far in [301.0, 485.0] {
            for _ in 0..90 {
                let a = chance.next() * TAU;
                let z = far + (chance.next() * 2.0 - 1.0) * chance.next() * 29.0;
                let radius = 0.7 + chance.next() * 0.8;
                pen.disk(cx + cos(a) * z * k, cy + sin(a) * z, radius, accent, 0.22 + chance.next() * 0.36);
            }
        }
    })
}

/// A ring with as many marks, some of them longer.
fn gear(page: &Page, minor: Rgb, radius: f64, [steps, spacing]: [usize; 2], strength: f64) -> Sheet {
    let Page { ink, accent, .. } = *page;
    let half = (radius + 28.0_f64).ceil();
    sheet(2.0 * half, 2.0 * half, |pen| {
        pen.shift(half, half);
        pen.circle(0.0, 0.0, radius);
        pen.line(&paint(ink, 0.16), 0.85);
        for nth in 0..steps {
            pen.turn(TAU / steps as f64);
            let (is_key, is_middle) = (nth % (spacing * 3) == 0, nth % spacing == 0);
            let (ink, strong, long) = match (is_key, is_middle) {
                (true, _) => (accent, 0.94, 14.0),
                (false, true) => (accent, 0.74, 9.0),
                _ => (ink, 0.33, 4.0),
            };
            pen.rect(&paint(ink, strength * strong), radius + 3.0, -0.48, long, if is_key { 1.6 } else { 1.0 });
            if is_key {
                pen.disk(radius + 22.0, 0.0, 1.3, minor, 0.8);
            }
        }
        for nth in count(4) {
            pen.turn(TAU * 0.25);
            pen.bow(0.0, 0.0, radius - 5.0, nth * 0.11, 0.26 + nth * 0.11);
            pen.line(&paint(accent, 0.68), 1.27);
        }
    })
}

impl Scene for Dial {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        let Page { accent, phone, .. } = self.page;
        let (ax, ay, [cx, cy]) = (p.dx * p.power, p.dy * p.power, middle(&self.page));
        pen.put(&self.sky, 0.0, 0.0);
        let (wide, tall) = if phone { (0.637, 0.86) } else { (1.0, 1.0) };
        pen.save_at(cx, cy, 0.0, wide, tall);
        self.wheels(pen, t, [ax, ay]);
        for nth in 0..TRACKS.len() {
            self.track(pen, nth, t, [ax, ay]);
        }
        pen.put(&self.rim, -251.0, -251.0);
        let a = t * 0.148 - 1.3 + ax * 0.38;
        let (x, y) = (208.0 * cos(a), 208.0 * sin(a));
        pen.cloud(x, y, [65.0, 56.0], accent, 0.47);
        pen.bow(0.0, 0.0, 208.0, a - 0.28, a + 0.28);
        pen.line(&paint(self.minor, 0.86), 2.0);
        pen.disk(x, y, 3.7, self.minor, 1.0);
        pen.restore();
        pen.soften(&self.page);
    }
}

impl Dial {
    fn wheels(&self, pen: &mut Pen, t: f64, [ax, ay]: [f64; 2]) {
        let Page { ink, accent, .. } = self.page;
        pen.save();
        pen.bend([1.0 + ax * 0.02, ay * 0.16, ax * 0.08, 1.0 + ay * 0.05, ax * 9.0, ay * 10.0]);
        for (gear, angle) in [(&self.large, t * 0.042), (&self.small, -t * 0.073)] {
            pen.save_at(0.0, 0.0, angle, 1.0, 1.0);
            pen.put(gear, -gear.wide() / 2.0, -gear.tall() / 2.0);
            pen.restore();
        }
        for nth in count(6) {
            let a = nth / 6.0 * TAU + t * 0.042;
            pen.lines(&[[251.0 * cos(a), 251.0 * sin(a)], [307.0 * cos(a), 307.0 * sin(a)]]);
            pen.line(&paint(ink, 0.12), 1.0);
            pen.save_at(306.0 * cos(a), 306.0 * sin(a), a, 1.0, 1.0);
            pen.lines(&[[-4.0, -7.0], [1.0, 0.0], [-4.0, 7.0]]);
            pen.line(&paint(accent, 0.68), 1.0);
            pen.restore();
        }
        pen.restore();
    }

    fn track(&self, pen: &mut Pen, nth: usize, t: f64, [ax, ay]: [f64; 2]) {
        let Page { ink, accent, phone, .. } = self.page;
        let [rx, ry, lean, a, v, b] = TRACKS[nth];
        let lean = if phone { lean * 1.73 } else { lean };
        pen.save_at(0.0, 0.0, lean + 0.05 * sin(0.28 * t + nth as f64) + 0.102 * ay, 1.0, 1.0);
        let z = a + t * v + 0.17 * ax;
        pen.dash((nth == 2).then_some([2.0, 6.0]));
        pen.egg([0.0, 0.0], [rx, ry], 0.0);
        pen.line(&if nth == 1 { paint(accent, 0.37) } else { paint(ink, 0.2) }, 1.1);
        pen.dash(None);
        for back in count(14) {
            let from = z - back * 0.039 * v.signum();
            pen.begin();
            pen.oval([0.0, 0.0], [rx, ry], 0.0, from, from - 0.042 * v.signum(), v > 0.0);
            pen.line(&paint(accent, 0.8 * (1.0 - back / 14.0)), 1.35);
        }
        let (x, y, size) = (rx * cos(z), ry * sin(z), b * if phone { 1.15 } else { 1.0 });
        self.moon(pen, [x, y], size, if nth > 0 { accent } else { self.minor }, 0.31 + 0.4 * sin(z));
        if b > 20.0 {
            pen.shift(x, y);
            pen.turn(-0.8 + sin(t * 0.38) * 0.17);
            for (wide, tall, open, ink, line) in
                [(1.64, 0.33, 0.8, paint(self.minor, 0.91), 1.55), (1.86, 0.37, 0.86, paint(accent, 0.48), 1.0)]
            {
                pen.begin();
                pen.oval([0.0, 0.0], [size * wide, size * tall], 0.0, -open, PI + open, false);
                pen.line(&ink, line);
            }
        }
        pen.restore();
    }

    fn moon(&self, pen: &mut Pen, [x, y]: [f64; 2], radius: f64, ink: Rgb, phase: f64) {
        let paper = self.page.paper;
        pen.save_at(x, y, y.atan2(x), 1.0, 1.0);
        pen.cloud(0.0, 0.0, [radius * 2.7; 2], ink, 0.13);
        pen.disk(0.0, 0.0, radius, paper, 1.0);
        pen.circle(0.0, 0.0, radius);
        let stops = [(0.0, ink, 0.86), (0.48, ink, 0.27), (0.73, ink, 0.04), (1.0, ink, 0.0)];
        pen.fill(&radial([-radius * 0.73, -radius * 0.49, 1.0], [0.0, 0.0, radius * 1.72], &stops));
        pen.line(&paint(ink, 0.72), 1.3);
        pen.bow(0.0, 0.0, radius, -FRAC_PI_2, FRAC_PI_2);
        pen.oval([0.0, 0.0], [phase.abs() * radius, radius], 0.0, FRAC_PI_2, -FRAC_PI_2, phase < 0.0);
        pen.fill(&paint(paper, 0.85));
        pen.restore();
    }
}
