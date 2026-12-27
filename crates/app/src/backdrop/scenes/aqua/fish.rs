//! The fish, and the way each goes to the pointer without leaving its place.

use super::{
    Aqua,
    body::body,
    fin::{BACK, BELLY, Fin, TAIL, WING},
    inks::{Inks, haze, oval},
};
use crate::backdrop::{
    Input, Page,
    hue::{Chance, linear, paint},
    pen::{Pen, Sheet},
    sums::{cos, count, exp, sin, square},
};

pub struct Fish {
    inks: Inks,
    dark: bool,
    body: Sheet,
    tail: Fin,
    back: Fin,
    belly: Fin,
    wing: Fin,
}

/// One of them: where it is, how large, which way it looks, how it leans, how much it shows, its time, and whether it
/// is of the slim kind.
struct Swims {
    at: [f64; 2],
    size: f64,
    way: f64,
    lean: f64,
    alpha: f64,
    q: f64,
    slim: bool,
}

const fn swims(at: [f64; 2], size: f64, way: f64, lean: f64, alpha: f64, q: f64, slim: bool) -> Swims {
    Swims { at, size, way, lean, alpha, q, slim }
}

const TALL: [Swims; 3] = [
    swims([146.0, 105.0], 0.737, 1.0, 0.028, 1.0, 0.0, false),
    swims([92.0, 569.0], 0.263, -1.0, 0.14, 0.67, 2.0, true),
    swims([227.0, 515.0], 0.465, -1.0, 0.098, 0.94, 2.4, false),
];
const WIDE: [Swims; 4] = [
    swims([109.0, 202.0], 0.339, -1.0, 0.24, 0.71, 0.75, true),
    swims([355.0, 114.0], 0.637, -1.0, 0.055, 0.92, 0.3, false),
    swims([409.0, 590.0], 0.301, 1.0, -0.114, 0.71, 2.0, true),
    swims([779.0, 634.0], 1.095, 1.0, 0.073, 1.0, 0.0, false),
];

impl Fish {
    pub fn new(inks: Inks, dark: bool, chance: &mut Chance) -> Self {
        Self {
            inks,
            dark,
            body: body(&inks, chance),
            tail: Fin::new(inks, dark, &TAIL, 64, 18.0, chance),
            back: Fin::new(inks, dark, &BACK, 32, 10.0, chance),
            belly: Fin::new(inks, dark, &BELLY, 32, 11.0, chance),
            wing: Fin::new(inks, dark, &WING, 16, 6.0, chance),
        }
    }

    fn draw(&self, pen: &mut Pen, fish: &Swims, [x, y]: [f64; 2], lean: f64, [phase, beat]: [f64; 2]) {
        let Inks { white, blue, sky, .. } = self.inks;
        let (size, slim) = (fish.size, fish.slim);
        let fine = size > 0.45;
        pen.save_at(x, y, 0.0, fish.way * size, size);
        pen.alpha = fish.alpha;
        pen.turn(lean);
        pen.scale(1.0 - 0.036 * (1.0 + sin(beat)), if slim { 0.86 } else { 1.0 });
        if size > 0.37 {
            haze(pen, [25.0, 5.0], [201.0, 133.0], blue, if self.dark { 0.18 } else { 0.14 }, 0.0);
            haze(pen, [-27.0, -29.0], [115.0, 88.0], sky, 0.15, 0.0);
        }
        let sway = 0.065 * sin(beat - 0.8);
        pen.save_at(83.0, 0.0, sway * 1.68, if slim { 0.75 } else { 1.0 }, 1.0);
        pen.shift(-83.0, 0.0);
        self.tail.draw(pen, beat - 1.55, phase, fine);
        pen.restore();
        let (wide, tall) = if slim { (0.85, 0.71) } else { (1.0, 1.0) };
        pen.save_at(0.0, 0.0, 0.0, wide, tall);
        self.back.draw(pen, beat + 0.12, phase + 0.87, fine);
        self.belly.draw(pen, beat - 0.51, phase + 0.2, fine);
        pen.restore();
        self.streamers(pen, beat);
        pen.fit(&self.body, -106.0, -66.0, 225.0, 132.0);
        let stroke = beat * 1.55;
        pen.save_at(-34.0, 10.0, 0.116 * sin(stroke), 0.89 + 0.1 * cos(stroke), 0.91 + 0.1 * sin(stroke));
        pen.shift(34.0, -10.0);
        self.wing.draw(pen, stroke - 0.9, phase, size > 0.4);
        pen.restore();
        if size > 0.37 {
            self.inks.jewel(pen, -31.0 + 13.0 * sin(phase), -40.0 - 3.0 * sin(phase), 2.65, 0.5 + 0.37 * cos(phase));
            self.inks.jewel(pen, 6.0 - 6.0 * sin(phase), 34.0, 1.9, 0.52 - 0.38 * cos(phase));
            // A light that breaks on the flank.
            for j in count(14) {
                let strong = (0.5 + 0.5 * cos(j * 0.64 - phase * 1.72)).powi(5);
                if strong > 0.08 {
                    let at = [j * 5.2 - 15.0, -13.0 + 9.0 * sin(j * 0.26 + phase * 0.91)];
                    oval(pen, at, [1.9, 0.97], white, 0.83 * strong, -0.36);
                }
            }
        }
        pen.restore();
    }

    /// The two that hang under it.
    fn streamers(&self, pen: &mut Pen, beat: f64) {
        let Inks { blue, ice, .. } = self.inks;
        for i in count(2) {
            let (v, b) = (beat - 0.87 * i, -49.0 - i * 6.0);
            let [near, far] = [10.0 * sin(v), 114.0 + 9.0 * sin(v - 1.3)];
            pen.start(b, 28.0);
            pen.curve(&[b + 7.0, 80.0 + near, 40.0 - i * 34.0, far, 135.0 - i * 47.0, 115.0 + 11.0 * sin(v - 2.6)]);
            pen.curve(&[36.0 - i * 33.0, far, b + 15.0, 72.0 + near, b + 13.0, 32.0]);
            let stops = [(0.0, blue, 0.9), (0.35, ice, 0.76), (1.0, blue, 0.11)];
            pen.fill(&linear([-42.0, 44.0], [95.0, 98.0], &stops));
            pen.line(&paint(if self.dark { ice } else { blue }, 0.79), 0.85);
        }
    }
}

impl Aqua {
    /// Each goes some of the way to there, as strongly as that.
    pub fn shoal(&self, pen: &mut Pen, t: f64, [to_x, to_y]: [f64; 2], power: f64) {
        let Page { phone, .. } = self.page;
        let all: &[Swims] = if phone { &TALL } else { &WIDE };
        for fish in all {
            let &Swims { at: [ax, ay], size, way, lean, q, .. } = fish;
            let is_large = size > 1.0;
            let (reach, depth) = if phone { (32.0, 10.0) } else { (96.0, if is_large { 14.0 } else { 20.0 }) };
            let time = t * (0.84 + 0.19 * (1.0 - size));
            let glide = time * 0.39 + q;
            let beat = 2.39 * time + 0.32 * sin(glide * 2.0) + q;
            let x = ax - way * if phone { 20.0 } else { 52.0 } * sin(glide) + way * 3.0 * cos(beat);
            let rise = if phone {
                6.0
            } else if is_large {
                10.0
            } else {
                12.0
            };
            let y = ay + rise * sin(0.59 * time + q) + 1.2 * sin(beat - 0.4);
            let near = exp(-square((to_y - y) / if phone { 235.0 } else { 335.0 }));
            let focus = power * (0.35 + 0.65 * near);
            let dx = ((to_x - x + way * size * 86.0) / reach * 0.64).tanh() * focus;
            let dy = ((to_y - y) / depth * 0.53).tanh() * focus;
            let (mut x, y) = (x + dx * reach, y + dy * depth);
            // The long fins need room on the side.
            let within = |x: f64, most: f64| ax + most * ((x - ax) / most).tanh();
            if !phone && ax < 160.0 {
                x = within(x, 70.0);
            }
            if is_large && x > ax {
                x = within(x, 72.0);
            }
            if phone && size > 0.6 {
                x = within(x, 30.0);
            }
            let dive = dy * if size > 0.6 { 0.087 } else { 0.136 };
            let lean = lean - 0.053 * cos(0.59 * time + q) + 0.017 * sin(beat) - dive;
            self.fish.draw(pen, fish, [x, y], lean, [time + q, beat]);
        }
    }
}

/// Where they go: to the pointer, and to where the water was touched.
pub fn called(input: &Input) -> ([f64; 2], f64) {
    let ([mut x, mut y], mut power) = ([input.x, input.y], input.power);
    for tap in &input.taps {
        let f = (1.0 - exp(-tap.age * 6.0)) * square(((3.5 - tap.age) / 2.6).clamp(0.0, 1.0));
        if f > 0.0 {
            let share = f / (f + power * (1.0 - f));
            x += (tap.x - x) * share;
            y += (tap.y - y) * share;
            power += f * (1.0 - power);
        }
    }
    ([x, y], power)
}
