//! A bench of wood and iron, and its shade.

use super::{
    Inks,
    leaves::{Leaf, curve, fallen, plain},
};
use crate::backdrop::{
    hue::{Chance, Paint, Rgb, linear, mix, paint},
    pen::Pen,
    sums::count,
};

fn slab(pen: &mut Pen, place: [f64; 4], radius: f64, with: &Paint, edge: Option<(Rgb, f64)>) {
    pen.slab(place, radius);
    pen.fill(with);
    if let Some((ink, alpha)) = edge {
        pen.line(&paint(ink, alpha), 0.9);
    }
}

pub fn bench(pen: &mut Pen, inks: &Inks, place: [f64; 4], leaves: &[Leaf], chance: &mut Chance) {
    let Inks { shadow, light, accent, dark, .. } = *inks;
    let (metal, steel) = (mix(shadow, light, 0.135), mix(accent, light, 0.54));
    let [x, y, angle, size] = place;
    pen.save_at(x, y, angle, size, size);
    inks.pool(pen, [5.0, 12.0], [174.0, 79.0], shadow, 0.85, 0.0);
    for i in count(6) {
        let shade = paint(shadow, if dark { 0.68 } else { 0.31 });
        slab(pen, [-94.0, -10.0 + 12.0 * i, 220.0, 10.0], 2.0, &shade, None);
    }
    for x in [-91.0, 91.0] {
        slab(pen, [x - 5.0, -35.0, 11.0, 79.0], 4.0, &plain(shadow), Some((metal, 1.0)));
        for y in [-27.0, 30.0] {
            pen.disk(x, y, 9.0, shadow, 1.0);
            pen.disk(x, y, 6.0, metal, 1.0);
        }
    }
    count(6).for_each(|i| slat(pen, inks, -32.0 + i * 11.0, [metal, steel], chance));
    let bevel = |from: [f64; 2], to: [f64; 2], base: Rgb| {
        let stops = [
            (0.0, shadow, 1.0),
            (0.13, steel, 1.0),
            (0.28, base, 1.0),
            (0.62, metal, 1.0),
            (0.91, shadow, 1.0),
            (1.0, base, 1.0),
        ];
        linear(from, to, &stops)
    };
    for side in [-1.0, 1.0] {
        pen.save_at(0.0, 0.0, 0.0, side, 1.0);
        slab(pen, [95.0, -33.0, 8.0, 66.0], 4.0, &paint(shadow, 0.7), None);
        let arm = bevel([92.0, 0.0], [100.0, 0.0], steel);
        slab(pen, [92.0, -36.0, 8.0, 69.0], 4.0, &arm, Some((shadow, 1.0)));
        for y in [-33.0, 28.0] {
            for (radius, ink) in [(6.0, shadow), (4.7, metal), (3.0, steel), (2.0, shadow)] {
                pen.disk(96.0, y, radius, ink, 1.0);
            }
            pen.disk(95.0, y - 1.0, 1.25, steel, 1.0);
        }
        for y in [-22.0, 17.0] {
            pen.bow(101.0, y, 5.0, -1.7, 3.8);
            pen.line(&plain(shadow), 3.6);
            pen.line(&paint(steel, 0.8), 1.1);
        }
        pen.restore();
    }
    let rail = bevel([0.0, 36.0], [0.0, 49.0], inks.tone(0.4, 0.6));
    slab(pen, [-116.0, 36.0, 232.0, 13.0], 4.0, &rail, Some((shadow, 1.0)));
    slab(pen, [-111.0, 37.0, 222.0, 6.0], 2.0, &plain(inks.tone(0.37, 0.64)), Some((steel, 0.68)));
    for x in [-105.0, -92.0, 92.0, 105.0] {
        pen.disk(x, 40.0, 2.5, shadow, 1.0);
        pen.disk(x - 0.5, 39.6, 1.54, steel, 1.0);
    }
    fallen(pen, &leaves[0], [-55.0, -9.0], 34.0, 0.74, 1.0);
    fallen(pen, &leaves[3], [-69.0, 5.0], 22.0, -0.55, 0.94);
    pen.restore();
}

/// One board of the seat, with the lines of its wood.
fn slat(pen: &mut Pen, inks: &Inks, y: f64, [metal, steel]: [Rgb; 2], chance: &mut Chance) {
    let Inks { shadow, light, .. } = *inks;
    let wood = inks.tone(chance.within(0.46, 0.57), chance.within(0.45, 0.83));
    slab(pen, [-114.0, y, 228.0, 11.0], 2.0, &plain(shadow), None);
    let stops = [
        (0.0, steel, 1.0),
        (0.14, wood, 1.0),
        (0.66, mix(wood, shadow, 0.22), 1.0),
        (0.91, mix(wood, shadow, 0.5), 1.0),
        (1.0, shadow, 1.0),
    ];
    let face = linear([0.0, y], [0.0, y + 10.0], &stops);
    slab(pen, [-113.0, y, 226.0, 9.5], 2.0, &face, Some((shadow, 1.0)));
    for _ in 0..18 {
        let (x, v) = (chance.within(-110.0, 87.0), chance.within(y + 1.0, y + 8.0));
        let bend = v + chance.within(-2.0, 2.0);
        let end = (x + chance.within(12.0, 66.0)).min(111.0);
        let ink = if chance.next() < 0.4 { light } else { shadow };
        let (alpha, wide) = (chance.within(0.19, 0.36), chance.within(0.29, 0.91));
        curve(pen, [x, v, x + 6.0, bend, end, v], ink, alpha, wide);
    }
    for x in [-91.0, 91.0] {
        pen.disk(x, y + 5.0, 1.9, shadow, 1.0);
        pen.disk(x - 0.32, y + 4.57, 1.27, steel, 1.0);
        pen.disk(x + 0.11, y + 4.75, 0.71, metal, 1.0);
    }
}
