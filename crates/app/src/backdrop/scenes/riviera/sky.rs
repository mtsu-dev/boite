//! What is far: a sun that sets in slices, torn clouds, three rows of hills and the sea.

use super::bay::{Bay, PAD, bar, falls, glow, line, plain, poly};
use crate::backdrop::{
    Page,
    hue::{Chance, Paint, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{count, sin, smooth, square},
};
use std::f64::consts::PI;

/// Across the page, and how high over the sea.
const FAR: [[f64; 2]; 18] = [
    [-1.0, 80.0],
    [0.0, 113.0],
    [0.16, 71.0],
    [0.22, 74.0],
    [0.32, 39.0],
    [0.37, 58.0],
    [0.45, 51.0],
    [0.54, 72.0],
    [0.565, 68.0],
    [0.61, 81.0],
    [0.65, 63.0],
    [0.73, 49.0],
    [0.79, 18.0],
    [0.88, 3.0],
    [0.917, 22.0],
    [0.96, 63.0],
    [1.0, 73.0],
    [2.0, 170.0],
];
const NEXT: [[f64; 2]; 13] = [
    [-1.0, 145.0],
    [0.0, 84.0],
    [0.2, 38.0],
    [0.28, 51.0],
    [0.34, 22.0],
    [0.43, 41.0],
    [0.57, 26.0],
    [0.686, 42.0],
    [0.746, 13.0],
    [0.846, 0.0],
    [0.9, 6.0],
    [1.05, 64.0],
    [2.0, 84.0],
];
const NEAR: [[f64; 2]; 11] = [
    [-1.0, 90.0],
    [0.0, 47.0],
    [0.13, 33.0],
    [0.4, 5.0],
    [0.6, 32.0],
    [0.7, 10.0],
    [0.8, 0.0],
    [0.925, 0.0],
    [0.976, 21.0],
    [1.1, 34.0],
    [2.0, 49.0],
];

struct Far<'a> {
    pen: &'a mut Pen,
    of: Bay,
    chance: &'a mut Chance,
}

pub fn sky(of: Bay, chance: &mut Chance) -> Sheet {
    sheet(of.wide(), of.page.h + 2.0 * PAD, |pen| {
        pen.shift(PAD, PAD);
        let mut far = Far { pen, of, chance };
        far.air();
        far.sun();
        far.hills();
        far.shore();
        far.sea();
    })
}

impl Far<'_> {
    fn some(&mut self) -> f64 {
        self.chance.next()
    }

    fn air(&mut self) {
        let Bay { page: Page { w, dark, phone, .. }, white, accent, fog, silver, sea, sun, radius, .. } = self.of;
        let of = self.of;
        let night = [
            (0.0, of.tint(0.49), 1.0),
            (0.31, of.tint(0.161), 1.0),
            (0.62, of.tint(0.037), 1.0),
            (0.82, of.tint(0.22), 1.0),
            (0.925, of.tint(0.61), 1.0),
            (1.0, fog, 1.0),
        ];
        let day = [
            (0.0, of.hot(0.49), 1.0),
            (0.38, of.hot(0.85), 1.0),
            (0.65, white, 1.0),
            (0.9, of.hot(0.73), 1.0),
            (1.0, white, 1.0),
        ];
        let air = falls(-PAD, sea, if dark { &night } else { &day });
        self.pen.rect(&air, -PAD, -PAD, of.wide(), sea + PAD + 2.0);
        let high = if phone { 146.0 } else { 208.0 };
        glow(self.pen, sun, [w * 0.67, high], accent, if dark { 0.85 } else { 0.57 });
        glow(self.pen, sun, [radius * 4.4, radius * 2.35], silver, 0.79);
        for _ in 0..420 {
            let (x, y) = (self.some() * of.wide() - PAD, self.some() * sea);
            let wide = 1.0 + self.some() * 0.75;
            let ink = if self.some() < 0.4 { accent } else { white };
            let alpha = self.some() * if dark { 0.61 } else { 0.27 };
            bar(self.pen, [x, y, wide, 1.0], ink, alpha);
        }
        for _ in 0..18 {
            let (y, x) = (self.some() * 178.0 - 54.0, self.some() * of.wide() - 0.45 * w);
            let (long, deep) = (w * (0.17 + self.some() * 0.61), self.some() * 23.0 + 3.0);
            let alpha = 0.11 + self.some() * 0.28;
            self.bank([x, y], long, deep, alpha);
        }
        for _ in 0..33 {
            let (y, x) = (sea - 14.0 - self.some() * 137.0, self.some() * of.wide() - w * 0.38);
            let (long, deep) = (w * (0.15 + self.some() * 0.5), 2.0 + self.some() * 13.0);
            let alpha = 0.05 + self.some() * 0.24;
            self.bank([x, y], long, deep, alpha);
        }
    }

    /// A cloud that the wind tore, whose edges take the light.
    fn bank(&mut self, [x, y]: [f64; 2], long: f64, deep: f64, alpha: f64) {
        let Bay { page: Page { dark, .. }, night, white, accent, sea, sun, .. } = self.of;
        let slope = (y - sea) * 0.00016 * if x < sun[0] { 1.0 } else { -1.0 };
        let (mut points, mut last) = (vec![[x, y]], 0.0);
        let ink = if dark { accent } else { white };
        for j in count(54) {
            let u = j / 54.0;
            let much = 0.1 + self.some() * 0.24 + 0.13 * sin(j * 0.41);
            let d = last * 0.62 + much * deep * sin(u * PI);
            let (x, y) = (x + long * u, y + slope * u * long);
            points.push([x, y - d]);
            if self.some() < 0.68 {
                let x = x - deep * self.some();
                let size = [deep * self.some() * 4.0 + 1.0, self.some() * 1.7];
                let alpha = alpha * self.some();
                bar(self.pen, [x, y - d * 0.13, size[0], size[1]], ink, alpha);
            }
            last = d;
        }
        points.push([x + long, y + slope * long]);
        points.push([x + long * 0.6, y + slope * long * 0.6 + deep * 0.11]);
        let ink = if dark { night } else { mix(accent, self.of.grey(0.61), 0.3) };
        poly(self.pen, &points, &paint(ink, alpha * 1.35));
    }

    fn sun(&mut self) {
        let Bay { white, accent, sun: [sx, sy], radius, .. } = self.of;
        glow(self.pen, [sx, sy], [radius * 1.9; 2], accent, 0.48);
        for i in count(2 * radius as usize + 1).map(|i| i - radius) {
            let half = (square(radius) - i * i).sqrt().round();
            let ink = self.of.hot(1.0 - 0.14 * smooth(i / radius));
            bar(self.pen, [sx.round() - half, sy + i, half * 2.0, 1.08], ink, 1.0);
        }
        for _ in 0..17 {
            let y = sy - radius * 0.52 + self.some() * radius * 1.33;
            let x = sx + (self.some() - 0.73) * radius * 3.0;
            let (wide, tall) = (self.some() * radius * 3.0, 0.4 + self.some() * 2.2);
            let alpha = self.some() * 0.52;
            bar(self.pen, [x, y, wide, tall], accent, alpha);
        }
        glow(self.pen, [sx, sy + 6.0], [radius * 5.0, 4.0], white, 0.96);
        glow(self.pen, [sx, sy + 11.0], [radius * 3.0, 1.3], white, 0.92);
    }

    fn hills(&mut self) {
        let of = self.of;
        let Bay { page: Page { dark, .. }, accent, fog, sea, .. } = of;
        let hill = if dark { of.tint(0.48) } else { mix(of.grey(0.37), accent, 0.34) };
        self.ridge(&FAR, &plain(mix(hill, fog, 0.42)), 10.0);
        self.ridge(&NEXT, &plain(hill), 7.0);
        self.ridge(&NEAR, &plain(if dark { of.tint(0.18) } else { of.grey(0.32) }), 6.0);
        let haze = falls(sea - 41.0, sea, &[(0.0, accent, 0.0), (1.0, fog, 0.4)]);
        self.pen.rect(&haze, -PAD, sea - 41.0, of.wide(), 42.0);
    }

    fn ridge(&mut self, tops: &[[f64; 2]], with: &Paint, rugged: f64) {
        let Bay { page: Page { w, phone, .. }, fog, sea, .. } = self.of;
        let (foot, high) = (sea + 1.0, if phone { 0.72 } else { 1.0 });
        let place = |[x, y]: [f64; 2]| [x * w, sea - y * high];
        for pair in tops.windows(2) {
            let ([a, b], [x, y]) = (place(pair[0]), place(pair[1]));
            let steps = ((x - a) / 6.0).round().max(2.0);
            let [mut px, mut py] = [a, b];
            for u in count(steps as usize + 1).skip(1).map(|i| i / steps) {
                let to_x = a + (x - a) * u;
                let rough = self.some() - 0.5 + 0.5 * sin(u * 11.0);
                let to_y = b + (y - b) * u + sin(u * PI) * rugged * rough;
                poly(self.pen, &[[px - 0.8, py], [to_x + 0.8, to_y], [to_x + 0.8, foot], [px - 0.8, foot]], with);
                if to_y < py {
                    let back = [to_x - 10.0 - self.some() * 29.0, to_y + self.some() * 39.0];
                    let alpha = self.some() * 0.12;
                    poly(self.pen, &[[px, py], [to_x, to_y], back], &paint(fog, alpha));
                }
                [px, py] = [to_x, to_y];
            }
        }
    }

    /// The town at the end of the water, and its cranes.
    fn shore(&mut self) {
        let of = self.of;
        let Bay { page: Page { w, phone, .. }, white, accent, silver, sea, sun, .. } = of;
        let high = if phone { 0.72 } else { 1.0 };
        for _ in 0..(w * 0.37).ceil() as usize {
            let x = self.some() * of.wide() - PAD;
            if (x - sun[0]).abs() < w * 0.085 {
                continue;
            }
            let tall = (1.0 + self.some().powi(3) * 16.0) * high;
            let wide = self.some() * 10.0 + 1.0;
            bar(self.pen, [x, sea - tall, wide, tall], of.tint(0.19), 0.73);
            let y = sea - self.some() * tall;
            let ink = if self.some() < 0.4 { white } else { accent };
            bar(self.pen, [x, y, 1.65, 1.2], ink, 0.93);
        }
        for u in [0.11, 0.24, 0.264, 0.51, 0.65, 0.685, 0.97] {
            let (x, y, reach) = (w * u, sea - 24.0 * high, high * 20.0);
            line(self.pen, &[[x - 4.0, sea], [x, y - 5.0], [x + 6.0, sea]], of.tint(0.19), 2.0, 1.0);
            let arm = [[x - reach, y + 3.0], [x + reach * 0.5, y], [x + reach * 0.15, y - 4.0], [x - reach, y + 3.0]];
            line(self.pen, &arm, of.tint(0.17), 1.2, 1.0);
            bar(self.pen, [x + 1.0, y - 6.0, 2.0, 1.5], silver, 1.0);
        }
    }

    fn sea(&mut self) {
        let of = self.of;
        let Bay { page: Page { h, dark, .. }, night, accent, fog, silver, sea, sun: [sx, _], radius, .. } = of;
        let (first, next) =
            if dark { (of.tint(0.5), of.tint(0.22)) } else { (of.hot(0.59), mix(accent, of.grey(0.4), 0.52)) };
        let water = [(0.0, first, 1.0), (0.35, next, 1.0), (1.0, of.tint(0.043), 1.0)];
        self.pen.rect(&falls(sea, sea + 160.0, &water), -PAD, sea, of.wide(), h + PAD - sea);
        glow(self.pen, [sx, sea + 5.0], [radius * 3.0, 151.0], accent, 0.81);
        for i in 0..5000 {
            let d = square(self.some()) * 141.0;
            let x = self.some() * of.wide() - PAD;
            let long = (1.0 + d * 0.13) * (1.0 + self.some() * 1.6);
            let tall = 0.5 + self.some();
            let ink = if self.some() < 0.5 { night } else { fog };
            let alpha = self.some() * 0.275;
            bar(self.pen, [x, sea + d, long, tall], ink, alpha);
            if i % 5 == 0 {
                let off = (self.some() + self.some() - 1.0) * (radius * 1.6 + d * 0.72);
                let tall = 0.65 + self.some() * 1.6;
                let ink = of.hot(self.some());
                let alpha = (1.0 - d / 145.0) * self.some();
                bar(self.pen, [sx + off - long * 0.5, sea + d, long * 1.6, tall], ink, alpha);
            }
        }
        glow(self.pen, [sx, sea], [radius * 2.8, 8.0], silver, 0.67);
    }
}
