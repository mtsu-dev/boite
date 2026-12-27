//! The leaves, each drawn once: two halves that fold along the rib between them.

use super::Inks;
use crate::backdrop::{
    hue::{Chance, Paint, Rgb, linear, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, exp, sin, square},
};

/// How large a leaf is drawn.
pub const SIDE: f64 = 224.0;

/// A leaf, its shape in the colour of the shade, and the same out of focus.
pub struct Leaf {
    pub image: Sheet,
    pub mask: Sheet,
    pub soft: Sheet,
}

/// Goes from one point to another by way of a third.
pub fn curve(pen: &mut Pen, [x, y, u, v, to_x, to_y]: [f64; 6], ink: Rgb, alpha: f64, wide: f64) {
    pen.start(x, y);
    pen.by([u, v], [to_x, to_y]);
    pen.line(&paint(ink, alpha), wide);
}

/// Puts a picture down around a place, turned.
pub fn stamp(pen: &mut Pen, image: &Sheet, [x, y]: [f64; 2], size: f64, angle: f64, alpha: f64, aspect: f64) {
    pen.save_at(x, y, angle, 1.0, 1.0);
    pen.alpha *= alpha;
    pen.fit(image, -size * aspect / 2.0, -size / 2.0, size * aspect, size);
    pen.restore();
}

/// One that lies on the ground.
pub fn fallen(pen: &mut Pen, leaf: &Leaf, [x, y]: [f64; 2], size: f64, angle: f64, alpha: f64) {
    stamp(pen, &leaf.soft, [x + size * 0.06, y + size * 0.1], size * 1.12, angle, alpha * 0.7, 1.0);
    stamp(pen, &leaf.mask, [x + 1.0, y + 1.6], size, angle, alpha * 0.8, 1.0);
    stamp(pen, &leaf.image, [x, y], size, angle, alpha, 1.0);
}

/// A maple and a ginkgo of each colour.
pub fn leaves(inks: &Inks, chance: &mut Chance) -> Vec<Leaf> {
    let dyes = [
        mix(inks.accent, inks.ink, 0.12),
        inks.tone(0.63, 0.82),
        inks.tone(0.42, 0.43),
        inks.tone(0.27, 0.75),
        inks.tone(0.13, 0.74),
    ];
    dyes.into_iter().flat_map(|dye| [false, true].map(|is_fan| leaf(inks, is_fan, dye, chance))).collect()
}

fn leaf(inks: &Inks, is_fan: bool, dye: Rgb, chance: &mut Chance) -> Leaf {
    let Inks { shadow, light, dark, .. } = *inks;
    let rim = if dark { mix(dye, light, 0.48) } else { mix(dye, shadow, 0.38) };
    let base = mix(dye, shadow, if dark { 0.82 } else { 0.13 });
    let tip = mix(dye, light, if dark { 0.06 } else { 0.46 });
    let foot = if is_fan { 20.0 } else { 8.0 };
    let image = sheet(SIDE, SIDE, |pen| {
        pen.round(true);
        pen.shift(112.0, 112.0);
        pen.scale(2.0, 2.0);
        curve(pen, [0.0, foot, 1.0, 35.0, -8.0, 49.0], shadow, 0.65, 1.8);
        curve(pen, [0.0, foot, 1.0, 35.0, -8.0, 49.0], rim, 0.97, 1.05);
        let ribs = if is_fan { ginkgo(pen, foot) } else { maple(pen, foot) };
        let stops = [(0.0, base, 1.0), (0.33, mix(base, dye, 0.47), 1.0), (0.82, tip, 1.0), (1.0, dye, 1.0)];
        pen.fill(&linear([-18.0, 20.0], [12.0, -42.0], &stops));
        pen.line(&paint(rim, 0.94), 1.15);
        pen.save();
        pen.clip();
        for (nth, rib) in ribs.into_iter().enumerate() {
            if is_fan {
                ray(pen, rib, foot, nth, [rim, shadow]);
            } else {
                lobe(pen, rib, foot, [rim, shadow]);
            }
        }
        for nth in 0..170 {
            let (x, y) = (chance.within(-43.0, 43.0), chance.within(-44.0, 23.0));
            let (radius, ink) = (chance.within(0.18, 0.86), if nth % 3 > 0 { shadow } else { light });
            pen.disk(x, y, radius, ink, chance.next() * 0.31);
        }
        pen.restore();
    });
    let mask = image.each(|_, _, [.., alpha]| {
        let [red, green, blue] = shadow.map(|part| (u32::from(part) * u32::from(alpha) / 255) as u8);
        [red, green, blue, alpha]
    });
    let soft = sheet(SIDE / 2.0, SIDE / 2.0, |pen| {
        pen.blurred(4.0, |pen| pen.fit(&mask, 0.0, 0.0, SIDE / 2.0, SIDE / 2.0));
    });
    Leaf { image, mask, soft }
}

/// Begins the path of a ginkgo, and says where its ribs end.
fn ginkgo(pen: &mut Pen, foot: f64) -> Vec<[f64; 2]> {
    let edge = |u: f64| {
        let angle = u * 1.04;
        let radius = 65.0
            - 14.0 * u * u
            - 19.0 * exp(-(u + 0.04).abs() * 15.0)
            - 4.0 * exp(-(u - 0.48).abs() * 40.0)
            - 5.0 * exp(-(u + 0.66).abs() * 32.0)
            + 1.1 * sin(57.0 * u)
            + 0.62 * sin(119.0 * u)
            + 1.4 * cos(16.0 * u);
        [radius * sin(angle), foot - radius * cos(angle)]
    };
    let [x, y] = edge(-1.0);
    pen.start(0.0, foot);
    pen.curve(&[-4.0, 7.0, -24.0, 0.0, x, y]);
    count(181).map(|j| edge(j / 90.0 - 1.0)).for_each(|[x, y]| pen.to(x, y));
    pen.curve(&[25.0, 2.0, 6.0, 9.0, 0.0, foot]);
    pen.close();
    count(49).map(|j| edge(j / 24.0 - 1.0)).collect()
}

/// The same of a maple: seven lobes, and teeth that point out along each.
fn maple(pen: &mut Pen, foot: f64) -> Vec<[f64; 2]> {
    const WAYS: [f64; 7] = [-2.06, -1.47, -0.74, 0.0, 0.73, 1.45, 2.06];
    const LONG: [f64; 7] = [24.0, 39.0, 50.0, 59.0, 48.0, 42.0, 27.0];
    const NOTCHES: [[f64; 2]; 8] = [
        [-2.86, 5.0],
        [-1.76, 11.0],
        [-1.1, 15.0],
        [-0.38, 16.0],
        [0.36, 15.0],
        [1.08, 13.0],
        [1.79, 10.0],
        [2.85, 5.0],
    ];
    const TEETH: [[f64; 2]; 9] = [
        [0.41, 1.0],
        [0.48, 1.05],
        [0.6, 1.23],
        [0.565, 0.82],
        [0.71, 0.89],
        [0.674, 0.56],
        [0.825, 0.54],
        [0.79, 0.31],
        [1.0, 0.0],
    ];
    let notch = |nth: usize| [NOTCHES[nth][1] * sin(NOTCHES[nth][0]), foot - NOTCHES[nth][1] * cos(NOTCHES[nth][0])];
    let mut ribs = Vec::new();
    pen.start(0.0, foot);
    for (nth, (way, long)) in WAYS.into_iter().zip(LONG).enumerate() {
        let wide = long * 0.205;
        let point = |u: f64, v: f64| [u * sin(way) + v * cos(way), foot - u * cos(way) + v * sin(way)];
        let up = TEETH.into_iter().map(|[u, v]| point(long * u, -wide * v));
        let down = TEETH.into_iter().rev().skip(1).map(|[u, v]| point(long * (u - 0.024), wide * v));
        let whole = [notch(nth)].into_iter().chain(up).chain(down).chain([notch(nth + 1)]);
        whole.for_each(|[x, y]| pen.to(x, y));
        ribs.push(point(long, 0.0));
    }
    pen.close();
    ribs
}

fn ray(pen: &mut Pen, [x, z]: [f64; 2], foot: f64, nth: usize, [rim, shadow]: [Rgb; 2]) {
    let u = (nth as f64 - 24.0) / 24.0;
    let (ink, alpha, wide) = if nth.is_multiple_of(3) { (shadow, 0.34, 1.35) } else { (rim, 0.58, 0.63) };
    curve(pen, [0.0, foot, x * 0.31 + 1.0, -9.0 + u * u * 14.0, x, z], ink, alpha, wide);
    let fork = [x * 0.403, foot * 0.34 + 0.56 * z + 2.0, x * 0.7, z * 0.82, x + 1.6, z];
    curve(pen, fork, rim, 0.44, 0.44);
}

fn lobe(pen: &mut Pen, [x, z]: [f64; 2], foot: f64, [rim, shadow]: [Rgb; 2]) {
    let long = x.hypot(z - foot);
    pen.save_at(0.0, foot, x.atan2(foot - z), 1.0, 1.0);
    pen.lines(&[[0.0, 0.0], [0.0, -long], [long * 0.39, -0.5 * long], [5.0, 0.0]]);
    pen.fill(&paint(shadow, 0.24));
    for j in count(10).skip(1) {
        let u = j * 0.071 + 0.11;
        for side in [-long, long] {
            let vein = [0.0, -long * u, side * 0.13, -long * (u + 0.062), side * 0.32, -long * (u + 0.29)];
            curve(pen, vein, rim, 0.38, if j % 2.0 > 0.0 { 0.44 } else { 0.71 });
        }
    }
    curve(pen, [0.8, 0.0, 0.7, -long * 0.6, 0.0, -long], shadow, 0.45, 1.2);
    curve(pen, [0.0, 0.0, -0.4, -long * 0.6, 0.0, -long], rim, 0.93, 1.14);
    pen.restore();
}

/// A leaf in the air: where it is, how high, how it turns, and how its two halves lean.
pub struct Flies {
    pub at: [f64; 2],
    pub z: f64,
    pub angle: f64,
    pub roll: f64,
    pub pitch: f64,
    pub alpha: f64,
    pub size: f64,
    pub kind: usize,
}

impl Flies {
    /// The lower it is, the nearer its shade and the sharper.
    pub fn shade(&self, pen: &mut Pen, leaves: &[Leaf], unit: f64, dark: bool) {
        let away = unit * (2.0 + self.z * 108.0);
        let (long, sharp) = (self.size * (1.0 + self.z * 0.57), crate::backdrop::sums::smooth(self.z * 5.0));
        let alpha = self.alpha * if dark { 0.96 } else { 0.32 } * (1.0 - 0.32 * self.z);
        let (at, aspect) = ([self.at[0] + 0.66 * away, self.at[1] + away], 0.68 + 0.32 * cos(self.roll).abs());
        let leaf = &leaves[self.kind];
        if sharp > 0.0 {
            stamp(pen, &leaf.soft, at, long, self.angle, alpha * sharp, aspect);
        }
        if sharp < 1.0 {
            stamp(pen, &leaf.mask, at, long, self.angle, alpha * (1.0 - sharp), aspect);
        }
    }

    pub fn draw(&self, pen: &mut Pen, leaves: &[Leaf], dark: bool) {
        let (leaf, long) = (&leaves[self.kind], self.size / (1.0 - 0.729 * self.z));
        let (sine, cosine) = self.pitch.sin_cos();
        pen.save_at(self.at[0], self.at[1], self.angle, 1.0, 1.0);
        for side in [-1.0, 1.0] {
            let roll = self.roll + side * (0.14 + 0.27 * self.z);
            pen.save();
            pen.bend([cos(roll), sine * sin(roll), 0.0, cosine, 0.0, 0.0]);
            let (left, from) = if side < 0.0 { (-long / 2.0, 0.0) } else { (-0.23, SIDE / 2.0) };
            let (of, to) = ([from, 0.0, SIDE / 2.0, SIDE], [left, -long / 2.0, long / 2.0 + 0.23, long]);
            pen.alpha = self.alpha;
            pen.cut(&leaf.image, of, to);
            let shade = sin(roll) * 0.62 + sine * 0.38;
            if shade > 0.05 {
                pen.alpha *= shade * if dark { 0.62 } else { 0.29 };
                pen.cut(&leaf.mask, of, to);
            }
            pen.restore();
        }
        pen.restore();
    }
}

/// Goes fast at first, then lies.
pub fn settle(of: f64) -> f64 {
    if of < 0.73 { of } else { 0.73 + 0.09 * (1.0 - square(1.0 - ((of - 0.73) / 0.18).clamp(0.0, 1.0))) }
}

pub fn plain(ink: Rgb) -> Paint {
    paint(ink, 1.0)
}
