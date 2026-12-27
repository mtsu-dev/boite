//! What is behind the metal, drawn once, and what calms the middle.

use super::{Thing, ring};
use crate::backdrop::{
    Page,
    hue::{Chance, Rgb, linear, paint},
    pen::{Pen, Sheet, sheet},
    sums::{count, sin},
};

/// How wide a bow is, where it begins and ends, and how thick it is.
const BOWS: [[f64; 4]; 6] = [
    [0.06, 0.87, 154.0, 2.1],
    [-1.71, -0.6, 163.0, 1.3],
    [2.43, 3.8, 177.0, 0.86],
    [2.81, 3.32, 188.0, 11.0],
    [2.23, 3.64, 200.0, 1.2],
    [-1.7, -1.47, 151.0, 8.0],
];

pub fn ground(page: &Page, things: &[Thing; 2]) -> Sheet {
    let Page { w, h, paper, ink, accent, phone, .. } = *page;
    let mut chance = Chance(332);
    sheet(w, h, |pen| {
        things.iter().for_each(|thing| behind(pen, page, *thing));
        for _ in 0..if phone { 22 } else { 47 } {
            let [x, y, a, b] = std::array::from_fn(|_| chance.next());
            let (x, y) = (x * w, y * h);
            if y > 0.235 * h && y < 0.69 * h {
                continue;
            }
            pen.disk(x, y, 0.57 + b * 1.5, ink, 0.36);
            if a > 0.58 {
                pen.circle(x, y, 3.0 + b * 4.0);
                pen.line(&paint(accent, 0.58), 1.0);
            }
        }
        pen.grain([w, h], [ink, paper], 674, 0.027);
    })
}

fn behind(pen: &mut Pen, page: &Page, [x, y, radius, _, sign]: Thing) {
    let Page { ink, accent, dark, .. } = *page;
    pen.cloud(x, y, [radius * 2.55, radius * 1.52], accent, if dark { 0.165 } else { 0.19 });
    pen.cloud(x + radius * 0.24, y, [radius * 0.91, radius * 0.8], ink, 0.095);
    let m = radius / 195.0;
    sweep(pen, [x, y], accent, m * 1.21, 0.68);
    sweep(pen, [x + 39.0 * m, y - 19.0 * m], ink, m * 1.09, 0.51);
    for side in [-1.0, 1.0] {
        for (j, i) in count(24).flat_map(|j| count(42).map(move |i| (j, i))) {
            let (px, py) = ((i - 20.0) * 7.6, (j - 11.0) * 7.6);
            let fade = 1.0 - (px * px / 25000.0 + py * py / 8300.0);
            let z = fade * (0.68 + 0.46 * sin(i * 0.157 - j * 0.18));
            if z > 0.0 {
                let (x, y) = (x + m * (px + side * 220.0), y + m * (py - side * 68.0 - 0.2 * px));
                pen.disk(x, y, m * z * 3.1, if sign > 0.0 { accent } else { ink }, 0.43);
            }
        }
    }
    pen.save_at(x, y, 0.0, m, m);
    pen.turn(-0.26);
    // Two broken tracks like fans, cut from one disc.
    for nth in 0..57 {
        let from = f64::from(nth) * 0.021 - 1.48;
        let long = if nth % 8 == 0 { 156.0 } else { 146.0 };
        let wide = if nth % 5 == 0 { 9.0 } else { 4.0 };
        ring(pen, [long; 2], 0.0, &paint(ink, 0.36), wide, [from, from + 0.008]);
    }
    for [from, to, size, wide] in BOWS {
        ring(pen, [size; 2], 0.0, &paint(accent, 0.54), wide, [from, to]);
    }
    for nth in count(5) {
        let some = [nth * 0.094 - 0.1, 2.94 - nth * 0.034];
        ring(pen, [222.0 + nth * 27.0, 127.0 + nth * 5.0], -0.05, &paint(ink, 0.34), 0.94, some);
    }
    pen.restore();
}

fn sweep(pen: &mut Pen, [x, y]: [f64; 2], ink: Rgb, size: f64, alpha: f64) {
    pen.save_at(x, y, 0.0, size, size);
    pen.turn(-0.16);
    pen.start(-433.0, 13.0);
    pen.curve(&[-207.0, -44.0, 4.0, -86.0, 261.0, -76.0]);
    pen.curve(&[552.0, -65.0, 219.0, -2.0, -135.0, 41.0]);
    pen.curve(&[206.0, -22.0, 436.0, -65.0, 186.0, -67.0]);
    pen.curve(&[-42.0, -70.0, -230.0, -31.0, -433.0, 13.0]);
    pen.fill(&paint(ink, alpha));
    pen.restore();
}

pub fn shade(page: &Page) -> Sheet {
    let Page { w, h, paper, .. } = *page;
    let stops = [
        (0.0, paper, 0.0),
        (0.224, paper, 0.0),
        (0.3, paper, 0.78),
        (0.37, paper, 0.995),
        (0.51, paper, 0.995),
        (0.59, paper, 0.47),
        (0.682, paper, 0.0),
        (1.0, paper, 0.0),
    ];
    sheet(w, h, |pen| pen.rect(&linear([0.0, 0.0], [0.0, h], &stops), 0.0, 0.0, w, h))
}
