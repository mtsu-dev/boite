//! What grows beside the path, and the leaves that already fell.

use super::{
    Inks,
    leaves::{Leaf, curve, fallen, plain, stamp},
    path::Way,
};
use crate::backdrop::{
    Page,
    hue::{Chance, Rgb, mix, paint},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, sin},
};
use std::f64::consts::TAU;

/// Grass, ferns, broad leaves and seeds, that are put down many times.
fn plant(inks: &Inks, kind: usize, chance: &mut Chance) -> Sheet {
    let blade = inks.tone(chance.within(0.24, 0.37), chance.within(0.18, 0.86));
    let bright = mix(blade, inks.light, 0.25);
    sheet(156.0, 156.0, |pen| {
        pen.round(true);
        pen.shift(78.0, 78.0);
        inks.pool(pen, [5.0, 6.0], [56.0, 48.0], inks.shadow, 0.7, 0.0);
        for i in count(13) {
            let angle = sin(i * 2.4) * 1.13 + i * 0.27;
            let (long, sway) = (chance.within(22.0, 67.0), chance.within(-18.0, 18.0));
            let ink = mix(blade, inks.shadow, chance.within(0.12, 0.75));
            if kind == 0 || kind == 3 {
                let wide = if kind == 0 { chance.within(3.0, 9.0) } else { chance.within(19.0, 31.0) };
                let at = [12.0 * sin(2.0 * i), 6.0 * cos(i)];
                leaflet(pen, inks, at, angle * 0.68, [long, wide], [ink, bright]);
                continue;
            }
            pen.save_at(0.0, 0.0, angle, 1.0, 1.0);
            curve(pen, [0.0, 0.0, sway * 0.1, -long * 0.5, sway, -long], blade, 0.9, 1.0);
            let many = if kind == 1 { 10 } else { 4 };
            for t in count(many + 1).skip(1).map(|j| j / many as f64) {
                let [x, y] = [sway * t * t, -t * long];
                if kind == 4 {
                    pen.disk(x, y, 2.0, inks.shadow, 0.8);
                    let seed = if i % 3.0 > 0.0 { bright } else { inks.accent };
                    pen.disk(x - 0.5, y - 0.7, chance.within(0.8, 2.1), seed, 0.85);
                    continue;
                }
                for side in [-1.0, 1.0] {
                    let angle = side * (1.3 - 0.72 * t) + sway / 36.0;
                    let size = [(1.22 - t) * long * 0.31 + 4.0, if kind == 1 { 4.0 } else { 11.0 }];
                    leaflet(pen, inks, [x, y], angle, size, [ink, bright]);
                }
            }
            pen.restore();
        }
    })
}

fn leaflet(pen: &mut Pen, inks: &Inks, at: [f64; 2], angle: f64, [long, wide]: [f64; 2], [ink, bright]: [Rgb; 2]) {
    pen.save_at(at[0], at[1], angle, 1.0, 1.0);
    pen.start(0.0, 0.0);
    pen.by([-wide * 0.8, -long * 0.66], [0.0, -long]);
    pen.by([wide, -long * 0.46], [0.0, 0.0]);
    pen.fill(&plain(ink));
    pen.line(&paint(inks.shadow, 0.75), 0.66);
    curve(pen, [0.0, 0.0, -wide * 0.8, -long * 0.66, 0.0, -long], bright, 0.6, 0.75);
    curve(pen, [0.0, 0.0, wide * 0.08, -long * 0.4, 0.0, -long * 0.85], inks.light, 0.28, 0.7);
    pen.restore();
}

pub fn plants(pen: &mut Pen, page: &Page, inks: &Inks, way: &Way, leaves: &[Leaf], chance: &mut Chance) {
    let (unit, Way { from, to, half, edge, .. }) = (inks.unit, way);
    let all: [Sheet; 5] = std::array::from_fn(|kind| plant(inks, kind, chance));
    for nth in 0..if page.phone { 175 } else { 205 } {
        let side = if chance.next() < 0.5 { 1.0 } else { -1.0 };
        let [x, y] = way.at(chance.within(*from, *to), side * (edge + chance.within(25.0, 390.0) * unit));
        if x < -100.0 || x > page.w + 100.0 || y < -100.0 || y > page.h + 100.0 {
            continue;
        }
        let (size, angle) = (chance.within(89.0, 209.0) * unit, chance.next() * TAU);
        stamp(pen, &all[nth % 5], [x, y], size, angle, chance.within(0.31, 0.78), 1.0);
    }
    for side in [-1.0, 1.0] {
        let mut s = *from;
        while s < *to {
            let [x, y] = way.at(s, side * (edge + chance.within(6.0, 23.0) * unit));
            let kind = if chance.next() < 0.6 { 0 } else { (chance.next() * 5.0) as usize };
            let size = chance.within(20.0, 69.0) * unit;
            stamp(pen, &all[kind], [x, y], size, chance.next() * TAU, 0.94, 1.0);
            for _ in 0..7 {
                let at = [x + chance.within(-16.0, 16.0), y + chance.within(-16.0, 16.0)];
                let radius = chance.next() * 1.5;
                let ink = if chance.next() < 0.4 { inks.light } else { inks.shadow };
                pen.disk(at[0], at[1], radius, ink, chance.next() * 0.32);
            }
            s += chance.within(7.0, 22.0) * unit;
        }
        for _ in 0..11 {
            let middle = chance.within(from + 50.0, to - 50.0);
            for _ in 0..4 {
                let s = middle + chance.within(-54.0, 54.0);
                let at = way.at(s, side * (edge - chance.within(-14.0, 28.0) * unit));
                let (size, angle) = (unit * chance.within(15.0, 35.0), chance.next() * TAU);
                let leaf = &leaves[chance.within(1.0, 9.0) as usize];
                fallen(pen, leaf, at, size, angle, chance.within(0.43, 0.85));
            }
        }
    }
    for _ in 0..if page.phone { 12 } else { 24 } {
        let at = way.at(chance.within(*from, *to), chance.within(-1.0, 1.0) * half);
        let (size, angle) = (chance.within(21.0, 46.0) * unit, chance.next() * TAU);
        let leaf = &leaves[chance.within(0.0, 8.0) as usize];
        fallen(pen, leaf, at, size, angle, chance.within(0.37, 0.84));
    }
}
