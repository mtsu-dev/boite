//! Stars of polished metal. How each leans at every pixel is worked out once; what it reflects goes by with the light
//! and the pointer.

mod ground;
mod metal;

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Paint, Rgb, linear, mix, paint},
    pen::{Pen, Sheet},
    sums::{cos, count, exp, sin, some},
};
use metal::Metal;
use std::f64::consts::{PI, TAU};

/// Where one is, how large it is, how it turns, and which of the two it is.
type Thing = [f64; 5];

pub struct Chrome {
    page: Page,
    things: [Thing; 2],
    low: Rgb,
    high: Rgb,
    glint: Rgb,
    edge: Rgb,
    star: Metal,
    ball: Metal,
    pearl: Metal,
    ground: Sheet,
    shade: Sheet,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { paper, ink, accent, dark, phone, .. } = *page;
    let (low, high) = if dark { (paper, ink) } else { (ink, paper) };
    let silver = |light: f64, tint: f64| mix(mix(low, high, light), accent, tint);
    let things = if phone {
        [[229.0, 527.0, 108.0, -0.23, 1.0], [114.0, 101.0, 68.0, -0.44, -1.0]]
    } else {
        [[837.0, 641.0, 189.0, -0.32, 1.0], [251.0, 126.0, 140.0, -0.43, -1.0]]
    };
    let studio = metal::studio(silver);
    Box::new(Chrome {
        page: *page,
        things,
        low,
        high,
        glint: silver(0.98, 0.12),
        edge: silver(0.67, 0.24),
        star: Metal::new(if phone { 139 } else { 204 }, true, &studio),
        ball: Metal::new(if phone { 49 } else { 79 }, false, &studio),
        pearl: Metal::new(27, false, &studio),
        ground: ground::ground(page, &things),
        shade: ground::shade(page),
    })
}

/// Some of an oval, as a line.
fn ring(pen: &mut Pen, size: [f64; 2], angle: f64, ink: &Paint, wide: f64, [from, to]: [f64; 2]) {
    pen.begin();
    pen.oval([0.0, 0.0], size, angle, from, to, false);
    pen.line(ink, wide);
}

impl Scene for Chrome {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        pen.put(&self.ground, 0.0, 0.0);
        let (dx, dy) = (p.dx * p.power, p.dy * p.power);
        let kick: f64 = p.taps.iter().map(|tap| sin(5.0 * tap.age) * exp(-tap.age * 2.2)).sum();
        let x = 0.32 * sin(0.51 * t) + dx * 0.43 + 0.29 * kick;
        let y = 0.21 * cos(0.72 * t) + dy * 0.53;
        let metals = [self.star.lit(x, y, t), self.ball.lit(-x, y, t), self.pearl.lit(x, -y, t)];
        for thing in self.things {
            self.thing(pen, thing, t, [dx, dy, kick], &metals);
        }
        pen.put(&self.shade, 0.0, 0.0);
        let k = if self.page.phone { 0.65 } else { 1.0 };
        for tap in p.taps.iter().filter(|tap| tap.age < 1.35) {
            let left = 1.0 - tap.age / 1.35;
            for nth in count(7) {
                let (a, r) = (nth * TAU / 7.0, (1.0 - exp(-tap.age * 4.0)) * k * (46.0 + 10.0 * (nth % 3.0)));
                self.shine(pen, [tap.x + r * cos(a), tap.y + r * sin(a)], left * k * 18.0, self.page.ink, left);
            }
        }
    }
}

impl Chrome {
    fn thing(&self, pen: &mut Pen, thing: Thing, t: f64, [dx, dy, kick]: [f64; 3], metals: &[Sheet; 3]) {
        let [x, y, radius, spin, sign] = thing;
        let [star, ball, pearl] = metals;
        let (m, time) = (radius / 195.0, t * 0.37 * sign);
        let x = x + m * (8.0 * sin(0.64 * t) + 24.0 * dx);
        let y = y + m * (12.0 * sin(time) + 16.0 * dy);
        pen.save_at(x, y, spin + 0.088 * sin(time + 0.9) + 0.09 * dy + 0.09 * kick, m, m);
        let orbit = self.orbit();
        let depth = 56.0 + 14.0 * cos(time + 0.8) + dy * 10.0;
        self.halo(pen, false, depth, &orbit);
        let put = |pen: &mut Pen, metal: &Sheet, at: [f64; 2], size: [f64; 2], angle: f64| {
            pen.save_at(at[0], at[1], angle, 1.0, 1.0);
            pen.fit(metal, -size[0], -size[1], size[0] * 2.0, size[1] * 2.0);
            pen.restore();
        };
        if sign > 0.0 {
            put(pen, star, [0.0, 0.0], [246.0 * (1.0 + kick * 0.05), 160.0], 0.035 + 0.07 * sin(time * 1.1));
            put(pen, star, [-218.0, -116.0], [52.0, 48.0], 0.46 + time * 0.4);
        } else {
            put(pen, ball, [-23.0, 0.0], [112.0, 112.0], 0.0);
            put(pen, star, [134.0, -24.0], [98.0, 93.0], 0.31 + time * 0.37);
        }
        self.halo(pen, true, depth, &orbit);
        for nth in count(5) {
            let phase = time * 0.84 + nth * 1.34 + 0.42;
            pen.alpha = some((sin(phase) + 0.36) * 3.0);
            if pen.alpha > 0.0 {
                let (radius, size) =
                    (284.0 + 18.0 * sin(phase * 1.8 + nth), 9.0 + 9.0 * (sin(nth * 3.2 + phase) + 1.0));
                put(pen, pearl, [radius * cos(phase), 112.0 * sin(phase)], [size; 2], 0.0);
            }
        }
        pen.restore();
        let flash = sin(t * 1.43 + sign * 3.0).powi(6);
        let first = [x + radius * if sign > 0.0 { 0.29 } else { -0.47 }, y - radius * 0.29];
        self.shine(pen, first, m * (23.0 + 49.0 * flash), self.glint, 0.72 + flash * 0.28);
        self.shine(pen, [x - radius * 0.64, y + radius * 0.21], m * (42.0 - 18.0 * flash), self.glint, 0.96);
    }

    fn orbit(&self) -> Paint {
        let (Self { low, high, glint, edge, .. }, Page { ink, accent, .. }) = (self, self.page);
        linear(
            [-327.0, 0.0],
            [334.0, 0.0],
            &[
                (0.0, *edge, 0.24),
                (0.168, *glint, 0.98),
                (0.27, accent, 1.0),
                (0.39, *low, 1.0),
                (0.48, *glint, 1.0),
                (0.64, *edge, 1.0),
                (0.71, *high, 1.0),
                (0.83, *low, 1.0),
                (0.85, accent, 1.0),
                (0.974, *glint, 1.0),
                (1.0, ink, 0.33),
            ],
        )
    }

    /// The half of the ring that is behind, or before.
    fn halo(&self, pen: &mut Pen, is_front: bool, depth: f64, orbit: &Paint) {
        let from = if is_front { 0.072 } else { PI + 0.06 };
        pen.begin();
        pen.oval([0.0, 0.0], [324.0, depth], 0.073, from, from + PI, false);
        pen.oval([0.0, 0.0], [324.0, depth - 12.0], 0.073, from + PI, from, true);
        pen.close();
        pen.fill(orbit);
        pen.line(&paint(self.glint, 0.7), 1.35);
        ring(pen, [348.0, depth + 6.0], 0.073, &paint(self.page.accent, 0.93), 1.8, [from, from + PI]);
    }

    /// A star of light.
    fn shine(&self, pen: &mut Pen, [x, y]: [f64; 2], size: f64, ink: Rgb, alpha: f64) {
        pen.save_at(x, y, -0.18, 1.0, 1.0);
        pen.alpha = alpha;
        pen.cloud(0.0, 0.0, [size, size * 0.93], self.page.accent, 0.54);
        for (tall, long) in [(1.0, 1.0), (-0.5, 0.42)] {
            pen.scale(1.0, tall);
            let (wide, high) = (size * long, 0.72 * size * long);
            pen.start(-wide, 0.0);
            pen.by([-1.0, -1.0], [0.0, -high]);
            pen.by([1.0, -1.0], [wide, 0.0]);
            pen.by([1.0, 1.0], [0.0, high]);
            pen.by([-1.0, 1.0], [-wide, 0.0]);
            pen.fill(&paint(ink, 1.0));
            pen.turn(0.78);
        }
        pen.restore();
    }
}
