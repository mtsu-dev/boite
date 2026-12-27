//! The road, seen from low over it. A distance is how many points under the horizon it is drawn.

use super::bay::{Bay, PAD, bar, falls, glow, light, line, plain, poly};
use crate::backdrop::{
    Page,
    hue::{Chance, Paint, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{count, square},
};

/// What of it is drawn once.
pub struct Road {
    of: Bay,
    flare: Sheet,
    wet: Sheet,
    shine: Sheet,
    base: Paint,
    paint: Paint,
    side: Paint,
    /// How far the eye sees, how wide the road is, and how low it goes.
    lens: f64,
    wide: f64,
    drop: f64,
    near: f64,
}

/// Where the eye is now.
pub struct Eye {
    pub distance: f64,
    pub burst: f64,
    pub zoom: f64,
    pub drift: f64,
    pub bend: f64,
    pub vanishing: f64,
}

/// One part of the road: from one lane to another, from one distance to the next, and how high each side is.
struct Strip {
    lanes: [f64; 2],
    from: f64,
    to: f64,
    high: [f64; 2],
}

impl Road {
    pub fn new(of: Bay, flare: Sheet, chance: &mut Chance) -> Self {
        let Bay { page: Page { phone, .. }, night, accent, fog, end, .. } = of;
        let near = if phone { 370.0 } else { 356.0 };
        let down = |stops: &[_]| falls(end, end + near, stops);
        Self {
            wet: wet(&of, chance),
            shine: shine(&of, chance),
            base: down(&[
                (0.0, of.tint(0.68), 1.0),
                (0.12, of.tint(0.33), 1.0),
                (0.32, mix(of.grey(0.14), accent, 0.096), 1.0),
                (0.8, of.grey(0.044), 1.0),
                (1.0, night, 1.0),
            ]),
            paint: down(&[
                (0.0, fog, 1.0),
                (0.31, of.hot(0.7), 1.0),
                (0.88, of.grey(0.47), 1.0),
                (1.0, of.grey(0.34), 1.0),
            ]),
            side: down(&[(0.0, of.tint(0.27), 1.0), (0.18, of.tint(0.14), 1.0), (0.6, night, 1.0), (1.0, night, 1.0)]),
            lens: if phone { 692.0 } else { 1460.0 },
            wide: if phone { 2.45 } else { 3.03 },
            drop: if phone { 29.0 } else { 52.0 },
            near,
            of,
            flare,
        }
    }

    /// The lamps on both sides, the farthest first.
    pub fn lamps(&self, eye: &Eye) -> Vec<[f64; 2]> {
        let least = self.lens * eye.zoom / self.near;
        let of =
            |off: f64, side: f64| self.things(eye, 24.0, off, [least, 146.0]).into_iter().map(move |[d, _]| [d, side]);
        let mut lamps: Vec<_> = of(9.7, 1.0).chain(of(21.7, -1.0)).collect();
        lamps.sort_by(|a, b| a[0].total_cmp(&b[0]));
        lamps
    }

    /// Things that far from each other along it, the farthest first: where each is drawn, and how far it is.
    fn things(&self, eye: &Eye, gap: f64, off: f64, [least, most]: [f64; 2]) -> Vec<[f64; 2]> {
        let first = off - eye.distance % gap;
        let mut z = first + ((most - first) / gap).floor() * gap;
        let mut all = Vec::new();
        while z > least {
            all.push([self.lens * eye.zoom / z, z]);
            z -= gap;
        }
        all
    }

    fn x(&self, eye: &Eye, d: f64, lane: f64) -> f64 {
        eye.vanishing + eye.bend * (1.0 - (-d / self.drop).exp()) + d * eye.drift + lane * self.wide * d
    }

    fn strip(&self, pen: &mut Pen, eye: &Eye, strip: &Strip, with: &Paint) {
        let Strip { lanes, from, to, high } = *strip;
        let place = |d: f64, side: usize| (self.x(eye, d, lanes[side]), self.of.end + d * high[side]);
        let step = |d: &f64| Some(d + 1.8 + d * 0.091);
        pen.begin();
        for d in std::iter::successors(Some(from), step).take_while(|d| *d < to).chain([to]) {
            let (x, y) = place(d, 0);
            pen.to(x, y);
        }
        let back = |d: &f64| Some(d - 1.8 - d * 0.091);
        for d in std::iter::successors(Some(to), back).take_while(|d| *d > from).chain([from]) {
            let (x, y) = place(d, 1);
            pen.to(x, y);
        }
        pen.fill(with);
    }

    /// The whole length of it, between two lanes.
    fn along(&self, pen: &mut Pen, eye: &Eye, lanes: [f64; 2], with: &Paint) {
        self.strip(pen, eye, &Strip { lanes, from: 0.05, to: self.near, high: [1.0; 2] }, with);
    }

    pub fn causeway(&self, pen: &mut Pen, eye: &Eye) {
        let of = self.of;
        let (tip, start, end) = (eye.vanishing + 5.0, of.sea + 3.0, of.end);
        let shade = linear([0.0, 0.0], [tip, 0.0], &[(0.0, of.tint(0.42), 0.63), (1.0, of.tint(0.19), 1.0)]);
        let way = [[-PAD, start], [tip, end], [tip + 26.0, end + 3.0], [tip, end + 7.0], [-PAD, start + 3.0]];
        poly(pen, &way, &shade);
        line(pen, &way[..2], of.hot(0.29), 1.25, 1.0);
        for u in count(12).skip(1).map(|i| i / 12.0) {
            let (x, y) = (tip - u * (tip + PAD), end - u * (end - start));
            bar(pen, [x, y + 2.0, 4.0, 14.0 - 6.0 * u], of.tint(0.22), 0.9 - u * 0.45);
            bar(pen, [x - 1.0, y + 15.0 - 6.0 * u, 7.0, 2.0], of.tint(0.22), 0.9 - u * 0.45);
            bar(pen, [x, y - 1.0, 2.7, 1.7], of.silver, 1.0);
        }
    }

    pub fn asphalt(&self, pen: &mut Pen, eye: &Eye, lamps: &[[f64; 2]]) {
        let Bay { page: Page { w, .. }, night, white, accent, fog, end, sun, radius, .. } = self.of;
        self.along(pen, eye, [-1.0, 1.0], &self.base);
        pen.save();
        pen.clip();
        // The lanes shine, but for where the wheels go.
        for q in [-0.605, 0.0, 0.605] {
            for (from, to, ink, alpha) in [
                (-0.26, 0.26, accent, 0.064),
                (-0.215, 0.215, white, 0.038),
                (-0.17, -0.117, night, 0.215),
                (0.116, 0.174, night, 0.208),
                (-0.037, 0.05, white, 0.028),
                (-0.274, -0.259, night, 0.58),
                (0.216, 0.224, white, 0.09),
            ] {
                self.along(pen, eye, [q + from, q + to], &paint(ink, alpha));
            }
        }
        pen.alpha = 0.94;
        pen.fit(&self.shine, sun[0] - radius * 4.0, end - 45.0, radius * 8.0, self.near * 1.14);
        for [d, side] in lamps {
            let x = self.x(eye, *d, 0.74 * side);
            if x >= -d && x <= w + d {
                pen.alpha = (d / 45.0).min(1.0) * 0.88;
                pen.fit(&self.shine, x - d, end + d * 0.76, 2.0 * d, 3.86 * d);
            }
        }
        pen.alpha = 0.66;
        for d in count(((self.near - 5.0) / 2.0).ceil() as usize).map(|row| 5.0 + row * 2.0) {
            let y = ((self.lens * eye.zoom / d + eye.distance) * 16.0) % 128.0;
            let place = [self.x(eye, d, -1.34), end + d, 2.68 * self.wide * d, 2.24];
            pen.cut(&self.wet, [0.0, y, 768.0, 1.0], place);
        }
        pen.alpha = 1.0;
        for [d, _] in self.things(eye, 24.0, 4.0, [self.lens * eye.zoom / self.near, 85.0]) {
            bar(pen, [-PAD, end + d, self.of.wide(), d * 0.022], night, 0.67);
            bar(pen, [-PAD, end + d + d * 0.022, self.of.wide(), 1.0], fog, 0.31);
        }
        self.lines(pen, eye, -1.0);
        self.lines(pen, eye, 1.0);
        pen.restore();
    }

    /// What is painted on one half of it.
    fn lines(&self, pen: &mut Pen, eye: &Eye, side: f64) {
        let Bay { night, accent, silver, end, .. } = self.of;
        self.along(pen, eye, [0.846 * side, 0.87 * side], &self.paint);
        self.along(pen, eye, [0.88 * side, 0.99 * side], &paint(night, 0.53));
        self.along(pen, eye, [0.91 * side, 0.918 * side], &paint(accent, 0.51));
        self.along(pen, eye, [0.97 * side, 0.976 * side], &paint(silver, 0.68));
        let sees = self.lens * eye.zoom;
        for [d, z] in self.things(eye, 6.0, 3.6, [sees / (self.near + 160.0), 145.0]) {
            let to = self.near.min(sees / (z - 2.65).max(0.4));
            if to <= d {
                continue;
            }
            let dash = Strip { lanes: [0.289 * side, 0.312 * side], from: d, to, high: [1.0; 2] };
            self.strip(pen, eye, &dash, &self.paint);
            let (lanes, last) = ([0.292 * side, 0.31 * side], to * (1.025 + eye.burst * 0.095));
            self.strip(pen, eye, &Strip { lanes, from: to, to: last, high: [1.0; 2] }, &paint(accent, 0.21));
            light(pen, &self.flare, [self.x(eye, d, 0.3 * side), end + d], (d * 0.073).max(2.5), 0.94);
        }
    }

    /// A lamp over the road, on its side.
    pub fn pole(&self, pen: &mut Pen, eye: &Eye, [d, side]: [f64; 2]) {
        let of = self.of;
        let Bay { page: Page { w, phone, .. }, night, white, accent, silver, end, .. } = of;
        let (x, y, k) = (self.x(eye, d, side), end + 0.65 * d, d * if phone { 0.93 } else { 1.0 });
        if x < -1.8 * d || x > w + 1.8 * d {
            return;
        }
        let top = y - 2.35 * k;
        let at = |u: f64, v: f64| [x - side * k * u, top + v * k];
        let thin = |u: f64, v: f64| [x + u * k, v];
        let (low, high) = (0.033, 0.011);
        let neck = top + 0.25 * k;
        poly(pen, &[thin(-low, y), thin(-high, neck), thin(high, neck), thin(low, y)], &plain(night));
        line(pen, &[thin(0.02, y), thin(0.006, neck)], of.tint(0.61), (k * 0.011).max(0.76), 1.0);
        let arm = [at(0.0, 0.27), at(0.035, 0.12), at(0.16, 0.02), at(0.52, -0.04)];
        line(pen, &arm, night, (k * 0.032).max(1.25), 1.0);
        line(pen, &arm, accent, (k * 0.009).max(0.72), 0.74);
        let head = [at(0.4, -0.038), at(0.48, -0.104), at(0.7, -0.12), at(0.758, -0.059), at(0.7, -0.028)];
        poly(pen, &head, &plain(night));
        let glass = [at(0.405, -0.018), at(0.743, -0.066), at(0.67, -0.013), at(0.47, 0.02)];
        poly(pen, &glass, &plain(silver));
        let lamp = at(0.59, -0.04);
        let beam = falls(lamp[1], y, &[(0.0, accent, 0.25), (0.51, accent, 0.063), (1.0, accent, 0.0)]);
        poly(pen, &[at(0.45, 0.0), at(0.71, -0.02), at(1.25, 2.59), at(0.04, 2.59)], &beam);
        light(pen, &self.flare, lamp, (0.61 * d).max(13.0), 1.0);
        light(pen, &self.flare, lamp, (0.31 * d).max(7.0), 1.0);
        line(pen, &[at(0.46, 0.0), at(0.7, -0.04)], white, (k * 0.022).max(1.45), 1.0);
        if eye.burst > 0.01 {
            let tail = [lamp[0] - side * d * eye.burst * 0.81, lamp[1] + 0.22 * d * eye.burst];
            line(pen, &[lamp, tail], of.hot(0.42), 2.0, 0.46 * eye.burst);
        }
        bar(pen, [x - 0.034 * k, y - 0.33 * k, 0.068 * k, 0.22 * k], of.tint(0.36), 1.0);
        bar(pen, [x - 0.036 * k, y - 0.24 * k, 0.072 * k, 0.027 * k], silver, 1.0);
    }

    pub fn barrier(&self, pen: &mut Pen, eye: &Eye, side: f64) {
        let of = self.of;
        let Bay { page: Page { w, .. }, night, accent, silver, end, .. } = of;
        for (low, high, with) in [
            (1.025, 0.775, &self.side),
            (0.92, 0.9, &plain(of.tint(0.56))),
            (0.8, 0.765, &plain(of.grey(0.41))),
            (0.78, 0.765, &plain(silver)),
            (0.76, 0.732, &plain(night)),
            (0.681, 0.627, &plain(of.tint(0.12))),
            (0.664, 0.644, &plain(of.tint(0.78))),
            (0.645, 0.629, &plain(of.hot(0.65))),
        ] {
            let rail = Strip { lanes: [side; 2], from: 0.05, to: self.near, high: [low, high] };
            self.strip(pen, eye, &rail, with);
        }
        let sees = self.lens * eye.zoom;
        for [d, z] in self.things(eye, 2.0, 1.0, [sees / self.near, 135.0]) {
            let (x, y, long) = (self.x(eye, d, side), end + d * 0.63, (d * 0.056).max(1.0));
            if x < -40.0 || x > w + 40.0 {
                continue;
            }
            bar(pen, [x - long * 0.5, y, long, 0.159 * d], night, 1.0);
            bar(pen, [x, y, long * 0.3, 0.13 * d], of.tint(0.45), 1.0);
            line(pen, &[[x, end + d * 0.82], [x, end + d]], night, 1.2, 0.88);
            let tail = sees / (z + 0.21 + eye.burst * 1.18);
            let streak = [[x, y], [self.x(eye, tail, side), end + tail * 0.63]];
            line(pen, &streak, accent, (d * 0.045).max(1.1), 1.0);
            line(pen, &streak, silver, (d * 0.015).max(0.85), 1.0);
            light(pen, &self.flare, [x, y], d * (0.15 + eye.burst * 0.09), 1.0);
        }
        if side > 0.0 {
            for [d, _] in self.things(eye, 6.0, 1.0, [sees / self.near, 96.0]) {
                self.arrows(pen, [self.x(eye, d, 1.0), end + 0.57 * d], d);
            }
        }
    }

    /// The sign that says which way the road bends.
    fn arrows(&self, pen: &mut Pen, [x, y]: [f64; 2], d: f64) {
        let (of, night, s) = (self.of, self.of.night, d * 0.32);
        if x > of.page.w + s {
            return;
        }
        bar(pen, [x - 0.023 * d, y - s * 0.57, 0.04 * d, s], night, 1.0);
        pen.save_at(x, y - s * 0.5, 0.0, 1.0, 1.0);
        pen.bend([1.0, 0.12, 0.0, 1.0, 0.0, 0.0]);
        let board = |half: [f64; 2]| [-s * half[0], -s * half[1], 2.0 * s * half[0], 2.0 * s * half[1]];
        for (half, ink) in [([0.59, 0.48], night), ([0.55, 0.44], of.tint(0.44)), ([0.51, 0.4], night)] {
            bar(pen, board(half), ink, 1.0);
        }
        for q in [-0.25, 0.19] {
            let arrow = [
                [q + 0.02, -0.345],
                [q + 0.26, -0.345],
                [q - 0.02, 0.0],
                [q + 0.26, 0.345],
                [q + 0.02, 0.345],
                [q - 0.251, 0.0],
            ];
            poly(pen, &arrow.map(|[u, v]| [u * s, v * s]), &plain(of.hot(0.47)));
        }
        pen.restore();
    }

    pub fn light(&self, pen: &mut Pen, at: [f64; 2], radius: f64, alpha: f64) {
        light(pen, &self.flare, at, radius, alpha);
    }
}

/// What the rain leaves on the road.
fn wet(of: &Bay, chance: &mut Chance) -> Sheet {
    sheet(768.0, 128.0, |pen| {
        let mut dash = |size: &dyn Fn(&mut Chance) -> [f64; 2], inks: [Rgb; 2], alpha: &dyn Fn(f64) -> f64| {
            let (x, y) = (chance.next() * 768.0, chance.next() * 128.0);
            let [wide, tall] = size(chance);
            let ink = inks[usize::from(chance.next() >= 0.52)];
            bar(pen, [x, y, wide, tall], ink, alpha(chance.next()));
        };
        for _ in 0..8100 {
            let size = |chance: &mut Chance| [1.0 + chance.next().powi(3) * 29.0, 0.4 + chance.next()];
            dash(&size, [of.night, of.fog], &|of| of * of * 0.28);
        }
        for _ in 0..460 {
            let size = |chance: &mut Chance| [chance.next() * 3.0, chance.next() * 17.0];
            dash(&size, [of.white, of.night], &|of| of * 0.1);
        }
    })
}

/// How a light shines in it.
fn shine(of: &Bay, chance: &mut Chance) -> Sheet {
    sheet(144.0, 230.0, |pen| {
        glow(pen, [72.0, 78.0], [72.0, 177.0], of.accent, 0.69);
        glow(pen, [72.0, 73.0], [29.0, 150.0], of.hot(0.43), 0.78);
        glow(pen, [72.0, 79.0], [9.0, 142.0], of.silver, 0.64);
        for _ in 0..1400 {
            let y = chance.next() * 230.0;
            let x = (chance.next() + chance.next() - 1.0) * (17.0 + y * 0.23);
            let wide = square(chance.next()) * (10.0 + y * 0.16);
            let tall = chance.next() * 2.2;
            let ink = if chance.next() < 0.3 { of.night } else { of.hot(chance.next()) };
            let alpha = chance.next() * (1.0 - y / 230.0) * (1.0 - x.abs() / 68.0);
            bar(pen, [72.0 + x - wide * 0.5, y, wide, tall], ink, alpha);
        }
    })
}
