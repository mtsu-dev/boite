//! The mountains and the firs of the bank, cut out of one line that is broken again and again.

use super::Place;
use crate::backdrop::{
    hue::{Chance, Rgb, linear, paint},
    pen::Pen,
};

/// What a mountain is like beside its line: how light, how broken, how large its firs, and whether light falls on it.
pub struct Rock {
    pub light: f64,
    pub broken: f64,
    pub trees: f64,
    pub crags: bool,
}

pub fn fir(pen: &mut Pen, chance: &mut Chance, [x, y]: [f64; 2], long: f64, ink: Rgb) {
    pen.save_at(x, y, (chance.next() - 0.5) * 0.084, 1.0, 1.0);
    let ink = paint(ink, 1.0);
    pen.rect(&ink, -0.011 * long, -long, 0.022 * long, long + 2.0);
    for side in [-1.0, 1.0] {
        pen.start(0.0, -long * 1.04);
        for nth in 0..23 {
            let f = 0.07 + f64::from(nth) * 0.039;
            let q = side * (0.018 + f * 0.139) * (0.57 + chance.next() * 0.68) * long;
            let y = long * (f - 1.0);
            pen.to(q * 0.27, y - long * 0.074);
            pen.to(q, y + long * 0.025);
            pen.to(q * 0.42, y + 0.008 * long);
            pen.to(q * 0.68, y + 0.031 * long);
            pen.to(0.0, y);
        }
        pen.to(0.0, 0.0);
        pen.fill(&ink);
    }
    pen.restore();
}

/// Breaks a line in two where it is long, and gives the points of it.
fn broken(chance: &mut Chance, from: [f64; 2], to: [f64; 2], much: f64, ridge: &mut Vec<[f64; 2]>) {
    let gap = to[0] - from[0];
    if gap < 2.0 {
        return ridge.push(from);
    }
    let up = (from[1] + to[1]) * 0.5 + (chance.next() - 0.5) * gap.powf(0.74) * much;
    let middle = [from[0] + gap * 0.5, up];
    broken(chance, from, middle, much, ridge);
    broken(chance, middle, to, much, ridge);
}

/// A mountain, of points that are how far along the page and how high over the shore.
pub fn rock(pen: &mut Pen, chance: &mut Chance, place: &Place, points: &[[f64; 2]], rock: &Rock) {
    let (w, shore) = (place.page.w, place.shore);
    let high = if place.page.phone { 0.77 } else { 1.0 };
    let points: Vec<_> = points.iter().map(|[x, y]| [x * w, shore - y * high]).collect();
    let mut ridge = Vec::new();
    points.windows(2).for_each(|two| broken(chance, two[0], two[1], rock.broken, &mut ridge));
    ridge.extend(points.last());
    let outline = |pen: &mut Pen| {
        pen.start(-2.0, shore);
        ridge.iter().for_each(|[x, y]| pen.to(*x, *y));
        pen.to(w + 1.0, shore);
        pen.close();
    };
    outline(pen);
    let stops = [(0.0, place.stone(rock.light * 0.72), 1.0), (1.0, place.stone(rock.light * 1.1), 1.0)];
    pen.fill(&linear([0.0, shore - 132.0], [0.0, shore], &stops));
    if rock.crags {
        pen.save();
        pen.clip();
        crags(pen, chance, place, &ridge);
        pen.restore();
    }
    if rock.trees == 0.0 {
        return;
    }
    for [x, y] in ridge {
        if chance.next() > 0.12 && y < shore - 1.0 {
            let long = (4.0 + (shore - y) * (0.16 + 0.48 * chance.next())) * rock.trees;
            fir(pen, chance, [x, y + 3.0], long, place.stone(rock.light * 0.81));
        }
    }
}

/// The light of the sun on the sides that see it.
fn crags(pen: &mut Pen, chance: &mut Chance, place: &Place, ridge: &[[f64; 2]]) {
    for nth in (5..ridge.len().saturating_sub(6)).step_by(3) {
        let [x, y] = ridge[nth];
        let sign = if x < place.sun[0] { 1.0 } else { -1.0 };
        if (ridge[nth + 4][1] - ridge[nth - 4][1]) * sign < 1.0 {
            continue;
        }
        let z = chance.next() * (place.shore - y) * 0.57;
        pen.lines(&[
            [x - 3.0, y - 2.0],
            [x + 6.0, y - 2.0],
            [x - sign * 5.0, y + z * 0.33],
            [x + sign * 3.0, y + z * 0.22],
            [x - sign * (z * 0.5), y + z],
        ]);
        pen.close();
        pen.fill(&paint(place.window, 0.03 + chance.next() * 0.09));
    }
}
