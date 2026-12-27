//! A bridge with two towers, its cables and its lamps, drawn once.

use super::bay::{Bay, PAD, bar, falls, glow, light, line, plain, poly};
use crate::backdrop::{
    Page,
    hue::{Chance, Paint, Rgb, mix},
    pen::{Pen, Sheet, sheet},
    sums::count,
};

/// Where its deck is.
#[derive(Clone, Copy)]
pub struct Deck {
    pub near: f64,
    pub span: f64,
    high: f64,
    level: f64,
    fall: f64,
    /// How much smaller its far tower is.
    small: f64,
}

impl Deck {
    pub fn new(of: &Bay) -> Self {
        let phone = of.page.phone;
        let (near, high, level) = if phone { (42.0, 90.0, 449.0) } else { (111.0, 78.0, 461.0) };
        let span = if phone { 135.0 } else { 265.0 };
        let small = if phone { 0.3 } else { 0.39 };
        Self { near, span, high, level, fall: (of.sea - level) / (span * 1.52), small }
    }

    /// How low it is there.
    pub fn at(&self, x: f64) -> f64 {
        self.level + self.fall * (x - self.near)
    }

    pub fn end(&self) -> f64 {
        self.near + self.span * 1.72
    }
}

pub struct Bridge {
    pub sheet: Sheet,
    pub deck: Deck,
    /// The lamps at the top of its towers, and how large each is.
    pub lamps: Vec<[f64; 3]>,
}

struct Smith<'a> {
    pen: &'a mut Pen,
    of: Bay,
    deck: Deck,
    flare: &'a Sheet,
    chance: &'a mut Chance,
    /// How large all of it is.
    size: f64,
    steel: Rgb,
    lamps: Vec<[f64; 3]>,
}

pub fn bridge(of: Bay, flare: &Sheet, chance: &mut Chance) -> Bridge {
    let Page { h, dark, phone, .. } = of.page;
    let (deck, size) = (Deck::new(&of), if phone { 0.63 } else { 1.0 });
    let steel = if dark { mix(of.grey(0.08), of.accent, 0.13) } else { mix(of.grey(0.1), of.accent, 0.09) };
    let mut lamps = Vec::new();
    let sheet = sheet(of.wide(), h + 2.0 * PAD, |pen| {
        pen.shift(PAD, PAD);
        let mut smith = Smith { pen, of, deck, flare, chance, size, steel, lamps: Vec::new() };
        let alpha = if dark { 0.44 } else { 0.19 };
        glow(smith.pen, [deck.near, deck.high + 140.0], [215.0, 335.0], of.accent, alpha);
        smith.cables();
        smith.tower(deck.near + deck.span, deck.small);
        smith.tower(deck.near, 1.0);
        smith.girders();
        smith.anchor();
        glow(smith.pen, [deck.near + deck.span, of.sea - 26.0], [deck.span * 0.82, 143.0], of.accent, 0.25);
        lamps = smith.lamps;
    });
    Bridge { sheet, deck, lamps }
}

impl Smith<'_> {
    fn bar(&mut self, place: [f64; 4], ink: Rgb, alpha: f64) {
        bar(self.pen, place, ink, alpha);
    }

    fn light(&mut self, at: [f64; 2], radius: f64, alpha: f64) {
        light(self.pen, self.flare, at, radius, alpha);
    }

    fn cables(&mut self) {
        let Deck { near, span, high, level, small, .. } = self.deck;
        let (far, tall) = (near + span, level - high);
        let top = self.deck.at(far) - tall * small;
        for side in [1.0, -1.0] {
            let (u, v) = (near + side * 37.0 * self.size, far + side * 37.0 * self.size * small);
            self.cable([-span * 1.24, high - 201.0], [u, high], 301.0, self.size * 4.8);
            self.cable([u, high], [v, top], 184.0, self.size * 3.5);
            self.cable([v, top], [far + span * 0.71, self.of.sea - 9.0], 38.0, 1.8);
        }
    }

    fn cable(&mut self, [x0, y0]: [f64; 2], [x1, y1]: [f64; 2], bow: f64, size: f64) {
        const STEPS: u32 = 84;
        let rim = if self.of.page.dark { self.of.tint(0.85) } else { self.of.hot(0.58) };
        let [mut px, mut py] = [x0, y0];
        for nth in 1..=STEPS {
            let u = f64::from(nth) / f64::from(STEPS);
            let (x, y) = (x0 + (x1 - x0) * u, y0 + (y1 - y0) * u + 4.0 * u * (1.0 - u) * bow);
            if nth % 4 == 0 {
                let hangs = [[x, y], [x, self.deck.at(x)]];
                line(self.pen, &hangs, self.steel, (size * 0.29).max(0.7), 0.91);
                if nth % 8 == 0 {
                    self.light([x, y], 7.0 + size * 1.8, 0.91);
                }
            }
            line(self.pen, &[[px, py], [x, y]], self.of.night, size, 1.0);
            let up = size * 0.45;
            line(self.pen, &[[px, py - up], [x, y - up]], rim, (size * 0.4).max(0.88), 0.96);
            [px, py] = [x, y];
        }
    }

    fn tower(&mut self, x: f64, s: f64) {
        let (of, tall) = (self.of, self.deck.level - self.deck.high);
        let (top, foot) = (self.deck.at(x) - tall * s, self.deck.at(x) + s * 132.0);
        let stops =
            [(0.0, of.tint(0.25), 1.0), (0.44, self.steel, 1.0), (0.87, of.night, 1.0), (1.0, of.tint(0.16), 1.0)];
        let body = falls(top, foot, &stops);
        self.leg(x, -1.0, s, [top, foot], &body);
        self.leg(x, 1.0, s, [top, foot], &body);
        let broad = self.size * s;
        for k in [0.043, 0.325, 0.69, 1.01] {
            let (half, y) = ((39.0 + 9.0 * k) * broad, top + tall * k * s);
            let (left, right) = (x - half, x + half);
            let v = if k > 0.98 { 34.0 } else { 16.0 } * s;
            let beam = [
                [left, y - 12.0 * s],
                [left + 14.0 * broad, y],
                [right - 14.0 * broad, y],
                [right, y - 12.0 * s],
                [right, y + v + 19.0 * s],
                [right - 20.0 * broad, y + v],
                [left + 20.0 * broad, y + v],
                [left, y + v + 19.0 * s],
            ];
            poly(self.pen, &beam, &plain(of.night));
            self.bar([left, y, 2.0 * half, v], self.steel, 1.0);
            self.bar([left, y, 2.0 * half, 2.0 * s], of.tint(0.53), 1.0);
            self.bar([left, y + v - 3.0 * s, 2.0 * half, 2.0 * s], of.tint(0.3), 1.0);
            for i in count(5) {
                self.bar([left + half * (0.2 + 0.4 * i), y + 4.0 * s, 3.0 * s, 1.8 * s], of.accent, 1.0);
            }
            if k < 0.1 {
                self.light([x, y + v], 21.0 * s, 0.86);
            }
        }
    }

    fn leg(&mut self, x: f64, side: f64, s: f64, [top, foot]: [f64; 2], body: &Paint) {
        let (of, broad) = (self.of, self.size * s);
        let (u, v, size) = (x + side * 37.0 * broad, x + side * 49.0 * broad, 9.0 * broad);
        let (lit, rim) = if of.page.dark { (of.tint(0.46), of.tint(0.85)) } else { (of.grey(0.47), of.hot(0.58)) };
        for (left, right, with) in [
            (-1.3, 1.3, body),
            (0.33, 1.3, &plain(lit)),
            (0.92, 1.3, &plain(of.tint(0.21))),
            (1.19, 1.34, &plain(rim)),
            (-1.33, -1.16, &plain(of.tint(0.4))),
        ] {
            let low = size * 1.45;
            let side =
                [[u + left * size, top], [u + right * size, top], [v + right * low, foot], [v + left * low, foot]];
            poly(self.pen, &side, with);
        }
        for i in count(14).skip(1) {
            let (y, x) = (top + (foot - top) * i / 14.0, u + (v - u) * i / 14.0);
            self.bar([x - size * 1.1, y, 2.4 * size, s], of.night, 0.68);
            self.bar([x + size * 0.7, y, 2.0 * s, 2.0 * s], of.silver, 0.84);
            if i % 3.0 == 0.0 {
                self.bar([x - size * 0.8, y - 5.0 * s, 2.0 * s, 9.0 * s], of.accent, 0.83);
            }
        }
        self.bar([u - size * 1.5, top - 6.0 * s, size * 3.0, 9.0 * s], of.tint(0.29), 1.0);
        self.bar([u - size * 1.7, top - 7.0 * s, size * 3.4, 1.7 * s], of.hot(0.43), 1.0);
        self.bar([u - s, top - 19.0 * s, s * 1.8, s * 14.0], of.tint(0.55), 1.0);
        self.light([u, top - 19.0 * s], 26.0 * s, 1.0);
        self.lamps.push([u, top - 19.0 * s, s]);
        self.bar([v - 26.0 * broad, foot - s * 26.0, 52.0 * broad, 33.0 * s], of.night, 1.0);
        self.bar([v + 18.0 * broad, foot - s * 26.0, 9.0 * broad, 33.0 * s], of.tint(0.35), 1.0);
        self.bar([v - 29.0 * broad, foot - s * 30.0, 58.0 * broad, 7.0 * s], self.steel, 1.0);
        self.bar([v - 29.0 * broad, foot - s * 30.0, 58.0 * broad, s], of.accent, 1.0);
        for _ in 0..93 {
            let x = v + (self.chance.next() - 0.81) * 60.0 * broad;
            let y = foot + 7.0 * s + self.chance.next() * 51.0 * s;
            let size = [self.chance.next() * 35.0 * s, self.chance.next() * 3.0];
            let alpha = self.chance.next() * 0.84;
            self.bar([x, y, size[0], size[1]], of.night, alpha);
        }
    }

    /// The deck, with its lamps and what goes on it.
    fn girders(&mut self) {
        let (of, deck, end) = (self.of, self.deck, self.deck.end());
        let long = end + PAD;
        for (up, down, ink) in
            [(-10.0, 36.0, of.night), (-8.0, -5.0, of.tint(0.52)), (1.0, 27.0, self.steel), (28.0, 30.0, of.tint(0.4))]
        {
            let (left, right) = (deck.at(-PAD), deck.at(end));
            let beam = [[-PAD, left + up], [end, right + up * 0.19], [end, right + down * 0.19], [-PAD, left + down]];
            poly(self.pen, &beam, &plain(ink));
        }
        for i in count(53) {
            let x = long * (1.0 - (1.0 - i / 52.0_f64).powf(1.39)) - PAD;
            let (s, y) = (1.0 - (x + PAD) / long * 0.8, deck.at(x));
            let brace = [[x, y + 1.0], [x, y + 26.0 * s], [x + 16.0 * s, y + 1.0]];
            line(self.pen, &brace, of.tint(0.54), 1.25 * s, 1.0);
            self.bar([x - 2.0 * s, y - 10.0 * s, 4.0 * s, 2.0 * s], of.hot(0.53), 1.0);
            if i % 3.0 == 0.0 {
                let pole = [[x, y - 8.0 * s], [x, y - 33.0 * s], [x + 4.0 * s, y - 36.0 * s]];
                line(self.pen, &pole, of.night, 1.8 * s, 1.0);
                self.light([x + 4.0 * s, y - 36.0 * s], 16.0 * s, 1.0);
            }
        }
        for _ in 0..55 {
            let (x, wide) = (long * self.chance.next() - PAD, self.chance.next() * 14.0);
            let ink = if self.chance.next() < 0.48 { of.accent } else { of.silver };
            self.bar([x, deck.at(x) - 4.0, wide, 1.24], ink, 0.74);
        }
    }

    /// Where it ends, on the rocks.
    fn anchor(&mut self) {
        let of = self.of;
        let (x, y, long) = (self.deck.end() - 4.0, self.deck.at(self.deck.end()), self.size * 42.0);
        let rocks = [
            [-1.8, 9.0],
            [-0.75, -3.0],
            [-0.34, -5.0],
            [-0.17, -13.0],
            [0.48, -13.0],
            [0.59, -5.0],
            [1.0, -4.0],
            [1.47, 9.0],
        ];
        poly(self.pen, &rocks.map(|[u, v]| [x + long * u, y + v]), &plain(of.tint(0.13)));
        self.bar([x - long * 0.3, y - 15.0, long * 0.96, 3.0], self.steel, 1.0);
        self.bar([x + long * 0.56, y - 15.0, long * 0.1, 13.0], of.tint(0.52), 1.0);
        self.bar([x + long * 0.2, y - 27.0, 3.0, 13.0], of.night, 1.0);
        self.light([x + long * 0.2 + 1.0, y - 27.0], 14.0, 1.0);
        for i in count(6) {
            self.bar([x - long + i * long * 0.38, y - 1.0, 2.7, 1.45], of.hot(0.47), 1.0);
        }
    }
}
