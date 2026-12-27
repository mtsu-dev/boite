//! A path of stones in a park in autumn. Leaves fall on it, and those that the pointer passes go up again.

mod bench;
mod boughs;
mod leaves;
mod path;
mod plants;

use crate::backdrop::{
    Input, Page, Scene,
    hue::{Chance, Rgb, mix},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, sin, smooth, square},
};
use leaves::{Flies, Leaf, plain, settle};
use path::Way;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy)]
struct Inks {
    paper: Rgb,
    ink: Rgb,
    accent: Rgb,
    shadow: Rgb,
    light: Rgb,
    dark: bool,
    /// How large all is, on a tall page or a wide one.
    unit: f64,
}

impl Inks {
    fn tone(&self, much: f64, hue: f64) -> Rgb {
        mix(self.paper, mix(self.ink, self.accent, hue), much)
    }

    fn pool(&self, pen: &mut Pen, at: [f64; 2], size: [f64; 2], ink: Rgb, alpha: f64, angle: f64) {
        pen.wash(at, size, angle, 0.0, &[(0.0, ink, alpha), (0.56, ink, alpha * 0.52), (1.0, ink, 0.0)]);
    }
}

/// Where a leaf is at first, how much of its fall is done, how large it is, and which.
type Falls = ([f64; 2], f64, f64, usize);

const TALL: [Falls; 9] = [
    ([256.0, 82.0], 0.12, 33.0, 0),
    ([61.0, 160.0], 0.52, 29.0, 3),
    ([364.0, 209.0], 0.3, 25.0, 2),
    ([128.0, 528.0], 0.22, 29.0, 1),
    ([42.0, 577.0], 0.67, 33.0, 0),
    ([365.0, 476.0], 0.57, 28.0, 4),
    ([166.0, 68.0], 0.79, 28.0, 1),
    ([318.0, 141.0], 0.94, 29.0, 4),
    ([178.0, 574.0], 0.6, 30.0, 2),
];
const WIDE: [Falls; 15] = [
    ([213.0, 590.0], 0.11, 51.0, 0),
    ([846.0, 113.0], 0.21, 51.0, 1),
    ([1054.0, 256.0], 0.58, 39.0, 0),
    ([500.0, 90.0], 0.52, 43.0, 0),
    ([74.0, 355.0], 0.3, 39.0, 3),
    ([577.0, 694.0], 0.42, 47.0, 2),
    ([966.0, 561.0], 0.16, 41.0, 0),
    ([324.0, 157.0], 0.75, 34.0, 3),
    ([88.0, 744.0], 0.78, 45.0, 2),
    ([1112.0, 66.0], 0.05, 36.0, 4),
    ([396.0, 617.0], 0.84, 42.0, 1),
    ([656.0, 172.0], 0.83, 33.0, 4),
    ([307.0, 698.0], 0.64, 42.0, 3),
    ([80.0, 486.0], 0.92, 38.0, 1),
    ([1090.0, 315.0], 0.73, 47.0, 1),
];

/// One that falls again and again.
struct Flight {
    falls: Falls,
    /// In seconds.
    lasts: f64,
    angle: f64,
    rock: f64,
    often: f64,
    wind: f64,
    twist: f64,
}

/// One that the pointer sent up.
struct Gust {
    at: [f64; 2],
    goes: [f64; 2],
    born: f64,
    spin: f64,
    angle: f64,
    lift: f64,
    size: f64,
    kind: usize,
    lasts: f64,
}

/// Where the pointer was, when, how much of it was felt, and which time it came.
type Before = ([f64; 2], f64, f64, u32);

pub struct Park {
    page: Page,
    inks: Inks,
    leaves: Vec<Leaf>,
    ground: Sheet,
    boughs: [Sheet; 2],
    flights: Vec<Flight>,
    wake: Vec<Gust>,
    before: Option<Before>,
    /// How far it went since the last leaf.
    debt: f64,
    chance: Chance,
}

pub fn new(page: &Page) -> Box<dyn Scene> {
    let Page { paper, ink, accent, dark, phone, .. } = *page;
    let (shadow, light) = if dark { (paper, ink) } else { (ink, paper) };
    let inks = Inks { paper, ink, accent, shadow, light, dark, unit: if phone { 0.57 } else { 1.0 } };
    let mut chance = Chance(19_841_017);
    let leaves = leaves::leaves(&inks, &mut chance);
    let ground = ground(page, &inks, &leaves, &mut chance);
    let boughs = [false, true].map(|is_fan| boughs::bough(page, &inks, &leaves, is_fan, &mut chance));
    let all: &[Falls] = if phone { &TALL } else { &WIDE };
    let flights = all.iter().enumerate().map(|(nth, falls)| Flight {
        falls: *falls,
        lasts: chance.within(8.7, 14.0),
        angle: chance.within(-2.7, 2.7),
        rock: if nth % 3 == 2 { 1.95 } else { 0.53 + 0.1 * (nth % 4) as f64 },
        often: chance.within(1.5, 2.9),
        wind: chance.within(0.63, 1.35),
        twist: if nth % 2 == 1 { 1.0 } else { -1.0 } * chance.within(0.5, 1.35),
    });
    let flights = flights.collect();
    let (wake, before) = (Vec::new(), None);
    Box::new(Park { page: *page, inks, leaves, ground, boughs, flights, wake, before, debt: 0.0, chance })
}

/// All that stands still.
fn ground(page: &Page, inks: &Inks, leaves: &[Leaf], chance: &mut Chance) -> Sheet {
    let (Page { w, h, dark, phone, .. }, Inks { accent, shadow, unit, .. }) = (*page, *inks);
    let way = Way::new(phone, unit);
    sheet(w, h, |pen| {
        pen.round(true);
        pen.rect(&plain(inks.tone(0.048, 0.48)), 0.0, 0.0, w, h);
        for nth in 0..if phone { 60 } else { 120 } {
            let at = [chance.next() * w, chance.next() * h];
            let size = [chance.within(40.0, 200.0), chance.within(35.0, 90.0)];
            let (ink, alpha) = if nth % 3 > 0 { (accent, 0.054) } else { (shadow, 0.26) };
            inks.pool(pen, at, size, ink, alpha, chance.next() * PI);
        }
        way.draw(pen, page, inks, chance);
        plants::plants(pen, page, inks, &way, leaves, chance);
        let seat = if phone { [282.0, 541.0, -1.09, 0.58] } else { [783.0, 653.0, -0.165, 1.02] };
        bench::bench(pen, inks, seat, leaves, chance);
        if dark {
            inks.pool(pen, [0.17 * w, 0.85 * h], [212.0 * unit, 103.0 * unit], accent, 0.093, -0.86);
            inks.pool(pen, [0.85 * w, 0.15 * h], [241.0 * unit, 96.0 * unit], accent, 0.087, -0.74);
        }
        let shade = boughs::shade(page, inks, leaves, chance);
        pen.alpha = if dark { 0.59 } else { 0.16 };
        pen.blurred(if phone { 4.0 } else { 7.0 }, |pen| pen.fit(&shade, 0.0, 0.0, w, h));
        pen.alpha = 1.0;
        pen.rect(&grain(inks, chance).tiles(), 0.0, 0.0, w, h);
        pen.fit(&veil(page), 0.0, 0.0, w, h);
    })
}

fn grain(inks: &Inks, chance: &mut Chance) -> Sheet {
    let mut dots = Vec::with_capacity(192 * 192 * 4);
    for _ in 0..192 * 192 {
        let is_dark = chance.next() < 0.56;
        let most = if is_dark { if inks.dark { 62.0 } else { 32.0 } } else { 15.0 };
        dots.extend(if is_dark { inks.shadow } else { inks.light });
        dots.push((square(chance.next()) * most) as u8);
    }
    Sheet::of(192, 192, dots)
}

/// How much is seen there: little behind the words and the box.
fn seen(page: &Page, x: f64, y: f64) -> f64 {
    let (a, b) = if page.phone {
        ((x - 195.0).abs() / 288.0, (y - 326.0).abs() / 186.0)
    } else {
        ((x - 585.0).abs() / 608.0, (y - 360.0).abs() / 269.0)
    };
    let far = (a.powi(4) + b.powi(4)).powf(0.25);
    let low = if page.phone { smooth((y - 601.0) / 82.0) } else { 0.0 };
    (1.0 - 0.96 * (1.0 - smooth((far - 0.41) / 0.65))) * (1.0 - low * 0.83)
}

fn veil(page: &Page) -> Sheet {
    let [wide, tall] = [page.w, page.h].map(|side| (side / 4.0).ceil() as usize);
    let most = if page.dark { 0.99 } else { 0.86 };
    let mut pixels = Vec::with_capacity(wide * tall * 4);
    for (y, x) in count(tall).flat_map(|y| count(wide).map(move |x| (y * 4.0, x * 4.0))) {
        pixels.extend(page.paper);
        pixels.push((255.0 * (1.0 - seen(page, x, y) * most)).round() as u8);
    }
    Sheet::of(wide, tall, pixels)
}

impl Scene for Park {
    fn draw(&mut self, pen: &mut Pen, t: f64, p: &Input) {
        let Page { w, h, dark, phone, .. } = self.page;
        pen.put(&self.ground, 0.0, 0.0);
        let wind = sin(t * 0.72) * 0.65 + sin(t * 1.37) * 0.29;
        let near = if phone { 0.49 } else { 1.0 };
        pen.save_at(-9.0, -12.0, 0.014 * wind + p.dy * p.power * 0.016, near, near);
        pen.put(&self.boughs[0], 0.0, 0.0);
        pen.restore();
        let (x, y, size) = if phone { (w + 30.0, 658.0, -0.445) } else { (w, h + 11.0, -1.0) };
        pen.save_at(x, y, 0.023 * wind - p.dx * p.power * 0.021, size, size);
        pen.put(&self.boughs[1], 0.0, 0.0);
        pen.restore();
        let mut air: Vec<_> = self.flights.iter().filter_map(|flight| self.falls(flight, t, wind, p)).collect();
        self.stir(t, p);
        air.extend(self.wake.iter().map(|gust| self.blown(gust, t)));
        self.pressed(p, &mut air);
        air.sort_by(|a, b| a.z.total_cmp(&b.z));
        air.iter().for_each(|leaf| leaf.shade(pen, &self.leaves, self.inks.unit, dark));
        air.iter().for_each(|leaf| leaf.draw(pen, &self.leaves, dark));
    }
}

impl Park {
    fn falls(&self, of: &Flight, t: f64, wind: f64, p: &Input) -> Option<Flies> {
        let (unit, ([from_x, from_y], phase, size, kind)) = (self.inks.unit, of.falls);
        let cycle = t / of.lasts + phase;
        let (n, u) = (cycle.floor(), cycle.fract());
        let (s, a) = ((settle(u) - settle(phase)) * of.lasts, of.angle + n * 7.64);
        let sway = |v: f64| sin(v * of.often * 0.84 + a) * 26.0 + sin(v * 0.56 + a) * 44.0;
        let speed = (0.86 + 0.47 * cos(a + 2.6)) * of.wind;
        let z = 1.0 - smooth(u / 0.91);
        let across = s * 9.0 * speed + (sway(s) - sway(0.0)) * 0.69 * of.wind + 38.0 * sin(4.0 * n) + wind * 16.0 * z;
        let down = s * (6.0 + 4.0 * sin(a)) + (cos(s * of.often + a) - cos(a)) * 16.0 + sin(n * 1.46) * 26.0;
        let mut x = from_x + unit * across + 22.0 * p.dx * p.power * z * unit;
        let mut y = from_y + unit * down + p.dy * p.power * 20.0 * z;
        let (reach, far) = (155.0 * unit, (x - p.x).hypot(y - p.y));
        if far < reach && p.power > 0.0 {
            let lift = smooth(1.0 - far / reach) * p.power * (0.25 + 0.75 * z) * 84.0 * unit;
            let way = (y - p.y).atan2(x - p.x) + 0.43;
            (x, y) = (x + cos(way) * lift, y + sin(way) * lift);
        }
        let alpha = seen(&self.page, x, y) * smooth(u / 0.065) * smooth((1.0 - u) / 0.104);
        let roll = of.rock * sin(s * of.often * 0.81 + a * 0.31) + 0.17 * sin(a + s * 0.65);
        let pitch = 0.65 * sin(s * of.often * 1.27 + a * 0.24) + 0.2 * cos(a + s * 0.64);
        (alpha >= 0.023).then(|| Flies {
            at: [x, y],
            z,
            angle: a + of.twist * s * 0.77 + 0.47 * sin(s * of.often + a),
            roll: roll * (z * 4.0).min(1.0),
            pitch: pitch * (z * 5.0).min(1.0),
            alpha,
            size: size * (1.0 + 0.11 * sin(n * 6.86)),
            kind,
        })
    }

    /// Leaves go up every so far along the way of the pointer.
    fn stir(&mut self, t: f64, p: &Input) {
        let before = self.before.replace(([p.x, p.y], t, p.power, p.gesture));
        self.wake.retain(|gust| t - gust.born < gust.lasts);
        let Some(([x, y], when, power, gesture)) = before else { return };
        if t < when {
            self.wake.clear();
        }
        if gesture != p.gesture || t <= when || t - when >= 0.25 || p.power <= 0.13 || power <= 0.1 {
            return;
        }
        let (dx, dy, step) = (p.x - x, p.y - y, if self.page.phone { 21.0 } else { 34.0 });
        let far = dx.hypot(dy);
        if far > 0.0 && far < 0.45 * self.page.w {
            let mut along = step - self.debt;
            while along <= far {
                self.gust([x + dx * along / far, y + dy * along / far], [dx / far, dy / far], t);
                along += step;
            }
            self.debt = (self.debt + far) % step;
        }
    }

    fn gust(&mut self, at: [f64; 2], [dx, dy]: [f64; 2], born: f64) {
        let chance = &mut self.chance;
        let (swirl, far) = (chance.within(-1.16, 1.16), chance.within(65.0, 145.0) * self.inks.unit);
        self.wake.push(Gust {
            at,
            goes: [far * (swirl * dy - dx * 0.4), far * (-swirl * dx - dy * 0.4)],
            born,
            spin: chance.within(-4.2, 4.2),
            angle: chance.within(-PI, PI),
            lift: chance.within(0.38, 0.72),
            size: chance.within(24.0, 41.0) * if self.page.phone { 0.75 } else { 1.0 },
            kind: (chance.next() * 4.0) as usize,
            lasts: chance.within(1.6, 2.6),
        });
        if self.wake.len() > 21 {
            self.wake.remove(0);
        }
    }

    fn blown(&self, of: &Gust, t: f64) -> Flies {
        let (dt, unit) = (t - of.born, self.inks.unit);
        let u = dt / of.lasts;
        let (z, k) = (of.lift * sin(PI * u.sqrt()), 1.0 - (1.0 - u).powi(3));
        let x = of.at[0] + k * of.goes[0] + unit * 22.0 * sin(of.angle + dt * 4.0) * z;
        let y = of.at[1] + k * of.goes[1] + unit * 32.0 * u;
        Flies {
            at: [x, y],
            z,
            angle: of.angle + of.spin * k + dt,
            roll: sin(dt * 5.0 + of.angle) * z * 2.1,
            pitch: cos(of.angle + dt * 3.0) * z * 1.5,
            alpha: smooth(dt / 0.14) * smooth((1.0 - u) / 0.52) * (0.15 + 0.85 * seen(&self.page, x, y)),
            size: of.size,
            kind: of.kind,
        }
    }

    /// Eight go up from where the page was pressed.
    fn pressed(&self, p: &Input, air: &mut Vec<Flies>) {
        let unit = self.inks.unit;
        for (tap, i) in p.taps.iter().flat_map(|tap| count(8).map(move |i| (tap, i))) {
            let u = (tap.age - i * 0.035) / (2.9 + 0.5 * sin(i));
            if u <= 0.0 || u >= 1.0 {
                continue;
            }
            let (z, a) = (sin(PI * u.sqrt()) * (0.45 + 0.23 * cos(i * 7.0)), i * 2.4 + u * 1.38);
            let far = (14.0 + (1.0 - (1.0 - u).powi(3)) * (144.0 + 47.0 * sin(i * 8.0))) * unit;
            let (x, y) = (tap.x + far * cos(a) + u * 60.0 * unit, tap.y + far * 0.77 * sin(a));
            air.push(Flies {
                at: [x, y],
                z,
                angle: (a + sin(i) * u * 9.0) % TAU,
                roll: sin(a + u * 8.0) * z * 3.0,
                pitch: cos(i + u * 7.0) * z * 1.8,
                alpha: smooth(u * 12.0) * smooth((1.0 - u) * 3.0) * (0.17 + 0.83 * seen(&self.page, x, y)),
                size: (34.0 + 11.0 * sin(i)) * if self.page.phone { 0.72 } else { 1.0 },
                kind: i as usize % 5,
            });
        }
    }
}
