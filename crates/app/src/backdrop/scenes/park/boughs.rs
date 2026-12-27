//! The trees: the shade of their branches on the path, and the two boughs that are nearest.

use super::{
    Inks,
    leaves::{Leaf, curve, plain, stamp},
};
use crate::backdrop::{
    Page,
    hue::{Chance, mix},
    pen::{Pen, Sheet, sheet},
    sums::{cos, sin},
};
use std::f64::consts::TAU;

pub fn shade(page: &Page, inks: &Inks, leaves: &[Leaf], chance: &mut Chance) -> Sheet {
    let Page { w, h, phone, .. } = *page;
    sheet(w / 2.0, h / 2.0, |pen| {
        pen.round(true);
        pen.scale(0.5, 0.5);
        let mut cast = |at: [f64; 2], angle: f64, long: f64, depth: u8| {
            branches(pen, inks, &leaves[0].mask, at, [angle, long], depth, chance);
        };
        if phone {
            cast([-20.0, -10.0], 0.6, 83.0, 5);
            cast([w + 24.0, 388.0], 2.0, 77.0, 5);
        } else {
            cast([-15.0, 12.0], 0.54, 174.0, 6);
            cast([758.0, -44.0], 0.35, 123.0, 5);
            cast([w + 20.0, 440.0], 2.3, 133.0, 5);
            cast([349.0, h + 10.0], -2.3, 96.0, 5);
        }
    })
}

fn branches(
    pen: &mut Pen,
    inks: &Inks,
    leaf: &Sheet,
    [x, y]: [f64; 2],
    [angle, long]: [f64; 2],
    depth: u8,
    chance: &mut Chance,
) {
    let (to, thick) = ([x + long * cos(angle), y + long * sin(angle)], f64::from(depth));
    let over = [(x + to[0]) / 2.0 + sin(angle) * long * 0.16, (y + to[1]) / 2.0 - cos(angle) * long * 0.16];
    curve(pen, [x, y, over[0], over[1], to[0], to[1]], inks.shadow, 0.93, thick * thick * 0.88);
    if depth > 1 {
        let next = [angle + chance.within(-0.55, 0.09), long * chance.within(0.6, 0.9)];
        branches(pen, inks, leaf, to, next, depth - 1, chance);
        let next = [angle + chance.within(0.23, 1.08), long * chance.within(0.55, 0.93)];
        branches(pen, inks, leaf, to, next, depth - 1, chance);
        return;
    }
    for _ in 0..12 {
        let size = chance.within(26.0, 104.0) * inks.unit;
        let x = to[0] + chance.within(-60.0, 60.0) * inks.unit;
        let y = to[1] + chance.within(-60.0, 60.0) * inks.unit;
        stamp(pen, leaf, [x, y], size, chance.next() * TAU, 0.82, 1.0);
    }
}

/// From where, over where, to where, how large its leaves are, how each is turned, and of which colour.
type Spray = ([f64; 6], f64, &'static [f64], usize);

const SPRAYS: [Spray; 14] = [
    ([45.0, 48.0, 28.0, 63.0, 59.0, 119.0], 108.0, &[1.32, 2.4, 3.8], 8),
    ([67.0, 50.0, 91.0, 26.0, 121.0, 22.0], 121.0, &[0.6, 1.83, 2.62], 8),
    ([38.0, 163.0, 36.0, 195.0, 14.0, 213.0], 82.0, &[1.3, 2.24, 3.4], 6),
    ([185.0, 31.0, 206.0, 16.0, 243.0, 40.0], 86.0, &[1.14, 2.27], 6),
    ([229.0, 68.0, 257.0, 72.0, 303.0, 56.0], 70.0, &[0.76, 1.71], 4),
    ([226.0, 8.0, 234.0, 5.0, 280.0, 0.0], 85.0, &[0.76, 2.18], 8),
    ([39.0, 155.0, 60.0, 189.0, 92.0, 198.0], 75.0, &[1.97, 2.96], 4),
    ([29.0, 91.0, 10.0, 110.0, 14.0, 143.0], 120.0, &[2.0, 3.12], 8),
    ([64.0, 49.0, 94.0, 55.0, 105.0, 90.0], 120.0, &[1.13, 2.25, 3.58], 6),
    ([196.0, 57.0, 230.0, 70.0, 234.0, 96.0], 98.0, &[1.94, 2.96], 2),
    ([77.0, 47.0, 114.0, 49.0, 121.0, 12.0], 123.0, &[0.8, 1.77], 4),
    ([34.0, 112.0, 36.0, 127.0, 68.0, 132.0], 107.0, &[1.84, 2.9], 2),
    ([6.0, 34.0, 41.0, 46.0, 66.0, 34.0], 136.0, &[0.67, 1.75, 2.72], 6),
    ([15.0, 35.0, 3.0, 53.0, 18.0, 85.0], 106.0, &[1.37, 2.25], 4),
];

/// A bough that comes from the corner, and turns as one piece in the wind.
pub fn bough(page: &Page, inks: &Inks, leaves: &[Leaf], is_fan: bool, chance: &mut Chance) -> Sheet {
    let image = sheet(450.0, 340.0, |pen| {
        pen.round(true);
        for (way, thick) in [
            ([-18.0, 19.0, 97.0, 103.0, 269.0, -16.0], 10.0),
            ([10.0, 38.0, 27.0, 84.0, 38.0, 164.0], 5.0),
            ([139.0, 44.0, 174.0, 49.0, 260.0, 76.0], 3.0),
            ([35.0, 128.0, 54.0, 164.0, 108.0, 177.0], 2.0),
        ] {
            branch(pen, inks, way, thick);
        }
        let mut hung = Vec::new();
        for (way, long, angles, kind) in SPRAYS {
            branch(pen, inks, way, 1.9);
            let [_, _, u, v, x, y] = way;
            let at = (y - v).atan2(x - u);
            let twig = |by: f64, far: f64| [x + cos(at + by) * far, y + sin(at + by) * far];
            let ([over_x, over_y], [to_x, to_y]) = (twig(0.34, 16.0), twig(-0.1, 24.0));
            curve(pen, [x, y, over_x, over_y, to_x, to_y], inks.tone(0.42, 0.52), 0.89, 1.0);
            pen.disk(x, y, 2.0, mix(inks.accent, inks.ink, 0.5), 0.77);
            for angle in angles {
                let size = long * chance.within(0.75, 1.16);
                let (sine, cosine) = angle.sin_cos();
                let x = x + (8.0 * cosine + 49.0 * sine) * size / 112.0;
                let y = y + (8.0 * sine - 49.0 * cosine) * size / 112.0;
                hung.push(([x, y], size, *angle, kind + usize::from(is_fan), chance.within(0.73, 1.0)));
            }
        }
        for ([x, y], size, angle, kind, alpha) in hung {
            let leaf = &leaves[kind];
            stamp(pen, &leaf.soft, [x + 5.0, y + 7.0], size * 1.1, angle, if page.dark { 0.84 } else { 0.19 }, 1.0);
            stamp(pen, &leaf.image, [x, y], size, angle, alpha * if page.dark { 0.88 } else { 0.81 }, 1.0);
        }
    });
    if !(page.phone && is_fan) {
        return image;
    }
    // Under the box, it goes little by little.
    image.each(|_, y, pixel| {
        let y = y as f64 / 126.0;
        let share = if y < 0.38 { y / 0.38 * 0.12 } else { (0.12 + (y - 0.38) / 0.62 * 0.88).min(1.0) };
        pixel.map(|part| (f64::from(part) * share).round() as u8)
    })
}

fn branch(pen: &mut Pen, inks: &Inks, [x, y, u, v, to_x, to_y]: [f64; 6], thick: f64) {
    let (bark, shine) = (inks.tone(0.42, 0.52), mix(inks.accent, inks.ink, 0.5));
    pen.start(x, y + thick);
    pen.by([u, v + thick * 0.42], [to_x, to_y]);
    pen.by([u, v - thick * 0.62], [x, y - thick]);
    pen.fill(&plain(mix(bark, inks.shadow, 0.71)));
    curve(pen, [x, y - thick, u, v - thick * 0.62, to_x, to_y], bark, 0.95, (thick * 0.14).max(0.75));
    curve(pen, [x, y + thick, u, v + thick * 0.42, to_x, to_y], shine, 0.63, 0.77);
}
