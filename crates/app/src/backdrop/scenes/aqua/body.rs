//! The body of a fish, drawn once: a round flank, a clear back and a silver belly.

use super::inks::{Inks, haze, oval, path};
use crate::backdrop::{
    hue::{Chance, Paint, Rgb, linear, paint, radial},
    pen::{Pen, Sheet, sheet},
    sums::{cos, count, sin, square},
};

const SHAPE: &str = "M-91-1Q-93-6-87-8C-69-20-57-40-23-46C28-56 49-11 94-12Q102-2 96 10C52 5 41 45-14 46C-50 47-72 26-82 11Q-88 9-89 5L-86 2Z";
/// What is seen through it goes around its shoulder.
const BANDS: [&str; 4] = [
    "M-65-36Q-34-40-34-44C-24-22-40-1-48 24Q-49-1-65-36",
    "M-21-48Q-9-52 6-51C36-11-4 3-2 40C-24 13 3-15-21-48",
    "M17-46L36-44Q63-19 25 21Q36-8 17-46",
    "M56-28L67-26Q80-9 55 6Q62-7 56-28",
];

fn fill(pen: &mut Pen, outline: &str, with: &Paint) {
    path(pen, outline);
    pen.fill(with);
}

fn line(pen: &mut Pen, outline: &str, ink: Rgb, alpha: f64, wide: f64) {
    path(pen, outline);
    pen.line(&paint(ink, alpha), wide);
}

pub fn body(inks: &Inks, chance: &mut Chance) -> Sheet {
    let Inks { white, blue, ice, .. } = *inks;
    sheet(450.0, 264.0, |pen| {
        pen.scale(2.0, 2.0);
        pen.shift(106.0, 66.0);
        pen.round(true);
        pen.save();
        path(pen, SHAPE);
        pen.clip();
        flank(pen, inks);
        scales(pen, inks, chance);
        belly(pen, inks);
        gill(pen, inks);
        pen.restore();
        path(pen, SHAPE);
        let edge = [(0.0, white, 1.0), (0.31, ice, 1.0), (0.58, blue, 0.48), (1.0, white, 1.0)];
        pen.line(&linear([0.0, -46.0], [0.0, 45.0], &edge), 1.45);
        line(pen, "M-63-28C-28-56 8-48 29-33", white, 0.75, 2.2);
        fill(pen, "M-51-29Q-26-49 5-39Q-26-40-37-30Q-43-27-51-29", &paint(white, 0.9));
        fill(pen, "M-25 -27 Q-5 -43 28 -25 Q13 -32 -5 -24 T-25 -27", &paint(ice, 0.45));
        haze(pen, [-26.0, -39.0], [31.0, 9.0], white, 0.47, -0.25);
        for _ in 0..38 {
            let x = -45.0 + chance.next() * 99.0;
            let y = -27.0 + chance.next() * 10.0 + 0.006 * square(x + 18.0);
            let size = [chance.next() * 1.45 + 0.2, chance.next() * 0.75 + 0.18];
            oval(pen, [x, y], size, ice, 0.38 + chance.next() * 0.61, x * 0.01);
        }
        eye(pen, inks);
        // Thin silver breaks up what the gill reflects.
        fill(pen, "M-80-2Q-73 15-52 14Q-69 19-80-2", &paint(ice, 0.59));
        fill(pen, "M-56-19Q-36-19-45 2Q-42-12-56-19", &paint(ice, 0.75));
        line(pen, "M-75-6Q-77 8-58 5", inks.deep, 0.45, 0.86);
        for i in count(32) {
            let u = i * 0.194;
            let at = [-57.0 + 11.0 * cos(u * 3.1), 8.0 + 8.0 * sin(u * 2.7)];
            oval(pen, at, [1.0 - 0.36 * sin(i), 0.48], ice, 0.27 + 0.19 * cos(i), 0.31 * sin(i));
        }
        inks.jewel(pen, -34.0, -39.0, 2.6, 0.91);
        inks.jewel(pen, 9.0, 34.0, 1.75, 0.9);
    })
}

fn flank(pen: &mut Pen, inks: &Inks) {
    let Inks { white, blue, ice, sky, deep, midnight, .. } = *inks;
    let stops = [
        (0.0, white, 1.0),
        (0.045, ice, 1.0),
        (0.12, blue, 1.0),
        (0.29, deep, 1.0),
        (0.51, blue, 0.8),
        (0.71, sky, 0.9),
        (0.87, ice, 1.0),
        (0.95, white, 1.0),
        (1.0, blue, 1.0),
    ];
    pen.rect(&linear([0.0, -49.0], [5.0, 49.0], &stops), -98.0, -52.0, 205.0, 106.0);
    haze(pen, [-25.0, -17.0], [84.0, 48.0], sky, 0.88, 0.0);
    haze(pen, [27.0, 19.0], [64.0, 32.0], deep, 0.92, -0.42);
    haze(pen, [76.0, 6.0], [46.0, 16.0], ice, 0.92, -0.28);
    let stops = [(0.0, midnight, 0.07), (0.28, midnight, 0.86), (0.6, deep, 0.61), (1.0, sky, 0.0)];
    for band in BANDS {
        fill(pen, band, &linear([0.0, -47.0], [0.0, 37.0], &stops));
        pen.line(&paint(ice, 0.22), 0.7);
    }
    haze(pen, [-16.0, 5.0], [68.0, 31.0], blue, 0.32, 0.0);
}

fn scales(pen: &mut Pen, inks: &Inks, chance: &mut Chance) {
    for row in -9..=9_i32 {
        let i = f64::from(row);
        let y = 40.0 * sin(i * 0.157);
        for j in count(20) {
            let x = -35.0 + j * 6.8 + 3.4 * f64::from(row & 1);
            let y = y * (1.0 - 0.007 * x.max(0.0)) + 2.0 * sin(x * 0.044) - 2.0;
            let light = 0.5 + 0.5 * cos(i * 0.54 + j * 0.58);
            pen.begin();
            pen.oval([x, y], [4.2, 3.8 - 0.22 * i.abs()], -0.18, -1.07, 1.34, false);
            pen.line(&paint(inks.ice, (0.02 + chance.next() * 0.28) * light + 0.038), 0.85);
            if chance.next() < 0.38 {
                let size = [chance.next() * 0.94 + 0.22, chance.next() * 0.5 + 0.15];
                oval(pen, [x + 3.0, y + 0.7], size, inks.white, 0.13 + chance.next() * 0.56, -0.54);
            }
        }
    }
}

fn belly(pen: &mut Pen, inks: &Inks) {
    let Inks { white, ice, sky, .. } = *inks;
    let stops = [(0.0, white, 0.81), (0.52, ice, 0.35), (1.0, white, 0.04)];
    fill(pen, "M-79-12Q-29-80 45-21C1-45-16-12-79-12", &linear([-13.0, -45.0], [-9.0, -12.0], &stops));
    let stops = [(0.0, white, 0.12), (0.37, ice, 0.72), (1.0, sky, 0.07)];
    fill(pen, "M-48 18C-3 36 56-5 102-4C51-7-12 58-48 18", &linear([-27.0, 34.0], [48.0, 5.0], &stops));
    line(pen, "M-31 31C30 34 48-12 98-7", ice, 0.63, 0.88);
    fill(pen, "M-86 9Q-32 84 57 21Q-13 57-86 9", &paint(white, 0.53));
    haze(pen, [-18.0, 40.0], [44.0, 5.0], white, 0.93, -0.03);
}

/// The gill, the cheek and the lip.
fn gill(pen: &mut Pen, inks: &Inks) {
    let Inks { white, blue, ice, sky, deep, midnight, .. } = *inks;
    let stops = [(0.0, ice, 0.91), (0.41, blue, 0.87), (0.82, deep, 0.87), (1.0, sky, 0.96)];
    let plate = radial([-64.0, -6.0, 0.0], [-64.0, -6.0, 39.0], &stops);
    fill(pen, "M-94-4C-73-30-42-40-32-24Q-23 0-43 26Q-72 41-94-4", &plate);
    haze(pen, [-54.0, 16.0], [25.0, 11.0], ice, 0.65, -0.42);
    fill(pen, "M-47-27Q-13-6-48 28Q-22-8-47-27", &paint(white, 0.72));
    line(pen, "M-39-24Q-26-6-41 18", white, 0.66, 1.2);
    line(pen, "M-47 21Q-34 10-36-7", deep, 0.8, 2.1);
    line(pen, "M-87-4C-81-14-72-17-65-18", ice, 0.93, 1.6);
    fill(pen, "M-91 1Q-80 5-72 1Q-81 8-91 4", &paint(midnight, 0.87));
    line(pen, "M-91-1L-87-1M-87 6L-82 6.8", white, 0.93, 1.5);
}

fn eye(pen: &mut Pen, inks: &Inks) {
    let Inks { white, black, ice, sky, deep, midnight, .. } = *inks;
    pen.save_at(-66.0, -6.0, 0.0, 0.79, 0.79);
    pen.shift(66.0, 5.0);
    oval(pen, [-66.0, -5.0], [9.7, 9.3], midnight, 1.0, 0.0);
    pen.egg([-66.0, -5.0], [8.7, 8.5], 0.0);
    let stops = [(0.0, white, 1.0), (0.3, sky, 1.0), (0.64, deep, 1.0), (1.0, white, 1.0)];
    pen.fill(&linear([-67.0, -14.0], [-65.0, 3.0], &stops));
    oval(pen, [-66.9, -5.0], [6.1, 6.2], black, 1.0, 0.0);
    oval(pen, [-68.4, -7.75], [2.1, 1.66], white, 1.0, -0.4);
    oval(pen, [-63.7, -3.3], [0.99, 0.74], ice, 0.78, 0.0);
    pen.restore();
}
