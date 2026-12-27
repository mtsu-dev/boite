//! Blocks of memory seen from a camera that drifts. How far things are is measured on the ground: a light goes from
//! one tower to the next.

mod mist;

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, exp, sin, some, square, wrap},
};
use mist::Mist;
use std::f64::consts::{PI, TAU};

struct Tower {
    x: f64,
    z: f64,
    radius: f64,
    tall: f64,
    shine: f64,
    phase: f64,
    wait: f64,
}

/// A tower as it is seen now.
struct Seen<'a> {
    x: f64,
    z: f64,
    of: &'a Tower,
    front: f64,
    value: f64,
    cap: f64,
}

pub struct Memory {
    page: Page,
    towers: Vec<Tower>,
    floaters: Vec<[f64; 6]>,
    frost: Rgb,
    slate: Rgb,
    bright: Rgb,
    far: Mist,
    plume: Mist,
    smoke: Mist,
    ether: Sheet,
    front: Sheet,
    glow: Sheet,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { ink, accent, dark, paper, .. } = *page;
    let mut chance = Chance(1902);
    let frost = mix(ink, accent, if dark { 0.42 } else { 0.65 });
    let light = if dark { mix(ink, accent, 0.13) } else { paper };
    let slate = mix(ink, accent, 0.33);
    let towers = towers(&mut chance);
    let floaters = (0..53).map(|_| std::array::from_fn(|_| chance.next())).collect();
    let glow = sheet(124.0, 124.0, |pen| {
        for (size, ink, alpha) in [(62.0, accent, 0.51), (35.0, accent, 0.96), (21.0, light, 0.72)] {
            pen.cloud(62.0, 62.0, [size; 2], ink, alpha);
        }
        pen.disk(62.0, 62.0, 4.7, light, 0.97);
    });
    Box::new(Memory {
        page: *page,
        towers,
        floaters,
        frost,
        slate,
        bright: mix(light, accent, 0.26),
        far: Mist::new(6543, [6, 3], 0.43, accent),
        plume: Mist::new(345, [5, 4], 0.33, slate),
        smoke: Mist::new(533, [4, 4], 0.44, accent),
        ether: ether(page, frost, &mut chance),
        front: front(page),
        glow,
    })
}

fn towers(chance: &mut Chance) -> Vec<Tower> {
    const PITCH: f64 = 83.0;
    let mut towers = Vec::new();
    for (j, i) in (-16..=9).flat_map(|j| (-16..=15).map(move |i| (f64::from(j), f64::from(i)))) {
        let (x, z) = (i * PITCH, j * PITCH);
        let gap = (sin(i * 1.27 + 0.41 * j) * cos(0.78 * j) + 0.9) * 0.22;
        if chance.next() < 0.43 - gap {
            continue;
        }
        let a = chance.next();
        let often = if (x * 0.82 - z * 0.57).abs() > 470.0 { 0.41 } else { 0.1 };
        let mut tall = 26.0 + chance.next() * 54.0 + a.powi(3) * (125.0 + 220.0 * often);
        if chance.next() < often {
            tall += chance.next() * 181.0;
        }
        let radius = 10.0 + chance.next() * 19.0;
        let [shine, phase, wait] = std::array::from_fn(|_| chance.next());
        towers.push(Tower { x, z, radius, tall, shine, phase: phase * TAU, wait });
    }
    towers
}

fn ground(page: &Page) -> f64 {
    if page.phone { 579.0 } else { 662.0 }
}

fn ether(page: &Page, frost: Rgb, chance: &mut Chance) -> Sheet {
    let Page { w, h, ink, accent, dark, .. } = *page;
    sheet(w, h, |pen| {
        pen.cloud(w * 0.48, h * 0.75, [w * 0.79, 385.0], accent, if dark { 0.48 } else { 0.35 });
        pen.cloud(w * 0.76, h * 0.87, [w * 0.55, 188.0], frost, 0.24);
        pen.cloud(w * 0.19, h * 0.18, [w * 0.53, 320.0], accent, 0.17);
        for _ in 0..80 {
            let x = chance.next() * w;
            let size = [square(chance.next()) * 37.0 + 3.0, 130.0 + square(chance.next()) * 609.0];
            pen.cloud(x, ground(page), size, accent, chance.next() * 0.086);
        }
        for _ in 0..310 {
            let [x, y, radius, alpha] = std::array::from_fn(|_| chance.next());
            pen.disk(x * w, y * h, 0.29 + radius * 0.92, ink, alpha * 0.35);
        }
    })
}

fn front(page: &Page) -> Sheet {
    let Page { w, h, paper, ink, phone, .. } = *page;
    let (high, low) = if phone { (0.28, 0.557) } else { (0.285, 0.614) };
    let stops = [
        (0.0, paper, 0.08),
        (0.17, paper, 0.016),
        (high, paper, 0.8),
        (0.382, paper, 0.88),
        (low - 0.092, paper, 0.89),
        (low, paper, 0.66),
        (low + 0.11, paper, 0.0),
        (1.0, paper, 0.04),
    ];
    sheet(w, h, |pen| {
        pen.rect(&linear([0.0, 0.0], [0.0, h], &stops), 0.0, 0.0, w, h);
        pen.grain([w, h], [ink, paper], 891, 0.023);
    })
}

/// From where the ground is seen at that time.
struct Camera {
    middle: [f64; 2],
    lens: f64,
    yaw: (f64, f64),
    tilt: (f64, f64),
    drift: [f64; 2],
}

impl Camera {
    fn new(page: &Page, k: f64, t: f64, p: &Input) -> Self {
        let yaw = 0.592 + 0.21 * sin(0.19 * t) + 0.18 * p.dx * p.power;
        let tilt = 0.718 + 0.092 * sin(t * 0.27) - 0.078 * p.dy * p.power;
        Self {
            middle: [page.w / 2.0, ground(page)],
            lens: 827.0 * k,
            yaw: yaw.sin_cos(),
            tilt: tilt.sin_cos(),
            drift: [48.0 * sin(t * 0.36) + p.dx * p.power * 57.0, 63.0 * cos(0.22 * t) + p.dy * p.power * 42.0],
        }
    }

    /// Where on the page a place is, how high over the ground.
    fn sees(&self, x: f64, z: f64, high: f64) -> [f64; 2] {
        let (sin, cos) = self.tilt;
        let near = self.lens / (1100.0 - z * cos - high * sin).max(10.0);
        [self.middle[0] + x * near, self.middle[1] + (z * sin - high * cos) * near]
    }
}

impl Scene for Memory {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        let Page { w, h, phone, .. } = self.page;
        let k = if phone { 0.59 } else { 1.0 };
        pen.put(&self.ether, 0.0, 0.0);
        self.far.drift(pen, t * 9.0, 0.0, [w * 1.43, h]);
        self.plume.drift(pen, -t * 5.0 + 208.0, -30.0, [w * 1.56, h + 50.0]);
        self.confetti(pen, t, p, false);
        let camera = Camera::new(&self.page, k, t, p);
        let mut seen: Vec<_> = self.towers.iter().filter_map(|tower| self.seen(&camera, tower, k, t, p)).collect();
        seen.sort_by(|one, other| one.z.total_cmp(&other.z));
        seen.iter().for_each(|tower| self.tower(pen, &camera, tower, k, t));
        pen.alpha = 1.0;
        self.smoke.drift(pen, 33.0 + t * 23.0, 0.0, [w * 1.54, h]);
        self.confetti(pen, t, p, true);
        pen.put(&self.front, 0.0, 0.0);
    }
}

impl Memory {
    fn seen<'a>(&self, camera: &Camera, of: &'a Tower, k: f64, t: f64, p: &Input) -> Option<Seen<'a>> {
        let Page { w, h, .. } = self.page;
        let (sin_yaw, cos_yaw) = camera.yaw;
        let x = of.x * cos_yaw - of.z * sin_yaw - camera.drift[0];
        let z = of.x * sin_yaw + of.z * cos_yaw - camera.drift[1];
        let foot = camera.sees(x, z, 0.0)[0];
        if !(-1240.0..=829.0).contains(&z) || !(-96.0..=w + 96.0).contains(&foot) {
            return None;
        }
        let level = 0.76 + 0.11 * cos(t * 0.72 + of.phase) + 0.11 * sin(t * 0.5 + 0.003 * x);
        let [top_x, top_y] = camera.sees(x, z, of.tall * level);
        let near = square(top_x - p.x) + square(top_y - p.y);
        let taps = p.taps.iter().map(|tap| {
            let d = (top_x - tap.x).hypot(top_y - tap.y) - tap.age * 451.0 * k;
            exp(-d * d / (8192.0 * k) - tap.age * 0.93)
        });
        let value = some(p.power * exp(-near / (16400.0 * k)) + taps.sum::<f64>());
        let cap = (of.tall * level + value * 72.0) * some((830.0 - z) / 200.0);
        let front = some((z + 1240.0) / 1000.0);
        (camera.sees(x, z, cap)[1] <= h + 90.0).then_some(Seen { x, z, of, front, value, cap })
    }

    fn tower(&self, pen: &mut Pen, camera: &Camera, seen: &Seen, k: f64, t: f64) {
        let Page { paper, accent, .. } = self.page;
        let &Seen { x, z, of, front, value, cap } = seen;
        let (sin_yaw, cos_yaw) = camera.yaw;
        let top = |a: f64, b: f64, high: f64| {
            let (dx, dz) = ((cos_yaw * a - sin_yaw * b) * of.radius, (sin_yaw * a + cos_yaw * b) * of.radius);
            camera.sees(x + dx, z + dz, high)
        };
        let [a, b, c, d] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| top(x, z, cap));
        let [b0, c0, d0] = [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| top(x, z, 0.0));
        let energy = (0.5 + 0.5 * cos(t * 1.36 + of.phase)).powi(6) * of.shine;
        let (side, active) = (of.shine * 0.14, value + 0.34 * energy);
        pen.alpha = some(0.07 + 0.84 * front + 0.5 * value);
        let steel = mix(paper, self.slate, 0.21);
        let face = linear(
            c,
            c0,
            &[
                (0.0, mix(steel, accent, 0.18 + active * 0.51), 0.83),
                (0.097, paper, 0.78),
                (0.72, paper, 0.49),
                (1.0, accent, 0.21),
            ],
        );
        let roof = paint(mix(self.slate, accent, 0.3 + energy * 0.46), 0.28 + side + 0.38 * value);
        for (corners, paint) in
            [([c, d, d0, c0], face), ([c, b, b0, c0], paint(paper, 0.46 + side)), ([a, b, c, d], roof)]
        {
            pen.lines(&corners);
            pen.close();
            pen.fill(&paint);
        }
        let lines: [(&[[f64; 2]], _); 3] = [
            (&[d0, d, a, b, b0], paint(self.frost, 0.2 + 0.39 * value)),
            (&[b, c, d], paint(self.bright, 0.26 + 0.36 * active)),
            (&[c, c0], paint(accent, 0.33 + 0.38 * value)),
        ];
        for (points, paint) in &lines {
            pen.lines(points);
            pen.line(paint, 0.85);
        }
        if of.shine > 0.68 {
            let age = wrap(of.wait + t * 0.195, 1.0);
            pen.lines(&[top(-1.0, 1.0, age * cap), top(1.0, 1.0, age * cap)]);
            pen.line(&paint(self.bright, 0.58 * sin(PI * age)), 0.85);
        }
        if active > 0.14 || of.shine > 0.92 {
            let m = k * (41.0 + 63.0 * active);
            pen.alpha *= some((active - 0.14) * 1.5 + if of.shine > 0.92 { 0.39 } else { 0.0 });
            pen.fit(&self.glow, c[0] - m, c[1] - m, m * 2.0, m * 2.0);
        }
        if of.shine > 0.9 {
            pen.alpha = 0.21 * front;
            pen.cloud(c[0], c[1], [10.0 * front + 0.2, 217.0], accent, 0.83);
        }
    }

    /// What floats up, before the towers or behind them.
    fn confetti(&self, pen: &mut Pen, t: f64, p: &Input, in_front: bool) {
        let Page { w, h, accent, phone, .. } = self.page;
        let k = if phone { 0.59 } else { 1.0 };
        for &[u, v, s, m, n, b] in self.floaters.iter().filter(|one| (one[3] > 0.45) == in_front) {
            let age = wrap(v + t * (0.61 + m) * 0.026, 1.0);
            let phase = b * TAU + 0.58 * t;
            let mut x = w * (u + 0.04 * sin(phase) + p.dx * 0.038 * p.power * m);
            let mut y = h * (1.12 - 1.23 * age);
            let near = p.power * exp(-(square(x - p.x) + square(y - p.y)) / 15588.0);
            x += 26.0 * cos(phase) * near;
            y -= 52.0 * near;
            let size = (5.0 + k * (3.0 + 30.0 * s * s)) * (1.0 + near) * (0.95 + 0.22 * sin(phase * 1.46));
            let strong = ((1.0 - age) * 8.0).min(age * 12.0).min(1.0);
            pen.alpha = (0.42 + 0.41 * square(sin(phase * 0.82))) * strong;
            if n > 0.36 {
                pen.fit(&self.glow, x - size, y - size, size * 2.0, size * 2.0);
                if n > 0.82 {
                    pen.rect(&paint(self.bright, 0.6), x - 0.54, y + 4.0, 1.0, size);
                }
                continue;
            }
            let r = size * 0.28;
            pen.save_at(x, y, -0.08 + 0.31 * sin(phase * 0.39), 0.5 + 0.5 * cos(phase).abs(), 1.0);
            pen.rect(&paint(accent, 0.24), -r, -r, r * 2.0, r * 2.0);
            pen.lines(&[[-r, -r], [r, -r], [r, r], [-r, r]]);
            pen.close();
            pen.line(&paint(self.frost, 0.78), 0.9);
            pen.rect(&paint(self.bright, 0.84), -r, -r, 0.53 * r, 0.53 * r);
            pen.restore();
        }
        pen.alpha = 1.0;
    }
}
