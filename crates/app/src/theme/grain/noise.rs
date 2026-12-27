//! The noise of `--grain-tile`: the `feTurbulence` of a style sheet, by the steps its standard gives.

use egui::{Color32, ColorImage};

/// How many points the tile has on each side. The noise turns a whole number of times in them, so the tiles join.
pub const SIDE: usize = 160;
/// `baseFrequency` and `numOctaves`.
const BASE: f32 = 0.85;
const OCTAVES: usize = 2;
/// The alpha that the filter gives to all of it, under the opacity of its layer.
const ALPHA: f32 = 0.14 * 0.85;
/// `saturate` at nothing: how much of its light each colour gives.
const LIGHT: [f32; 3] = [0.2126, 0.7152, 0.0722];

const SIZE: usize = 256;

struct Lattice {
    order: [usize; SIZE],
    /// One set for each colour.
    slopes: [[[f32; 2]; SIZE]; 4],
}

impl Lattice {
    fn new() -> Self {
        let mut seed = 1_i64;
        let mut next = || {
            seed = 16_807 * (seed % 127_773) - 2_836 * (seed / 127_773);
            if seed <= 0 {
                seed += 2_147_483_647;
            }
            seed as usize
        };
        let mut slopes = [[[0.0; 2]; SIZE]; 4];
        for slope in slopes.as_flattened_mut() {
            let [x, y] = std::array::from_fn(|_| (next() % (2 * SIZE)) as f32 / SIZE as f32 - 1.0);
            let long = x.hypot(y);
            *slope = [x / long, y / long];
        }
        let mut order = std::array::from_fn(|nth| nth);
        for nth in (1..SIZE).rev() {
            order.swap(nth, next() % SIZE);
        }
        Self { order, slopes }
    }

    /// The noise of one colour at a point, on a lattice that starts again after `turn` steps.
    fn at(&self, colour: usize, x: f32, y: f32, turn: usize) -> f32 {
        let (left, top) = (x.floor(), y.floor());
        let (x, y) = (x - left, y - top);
        let corner = |right: usize, below: usize| {
            let [column, row] = [left as usize + right, top as usize + below].map(|step| step % turn % SIZE);
            let [across, down] = self.slopes[colour][self.order[(self.order[column] + row) % SIZE]];
            (x - right as f32) * across + (y - below as f32) * down
        };
        let ease = |way: f32| way * way * (3.0 - 2.0 * way);
        let mix = |one: f32, other: f32, way: f32| one + ease(way) * (other - one);
        mix(mix(corner(0, 0), corner(1, 0), x), mix(corner(0, 1), corner(1, 1), x), y)
    }
}

/// The tile, once for the life of the window.
pub fn tile() -> ColorImage {
    let lattice = Lattice::new();
    let grey = |nth: usize| {
        let [x, y] = [nth % SIDE, nth / SIDE].map(|at| (at as f32 + 0.5) * BASE);
        let light = |(colour, share): (usize, &f32)| {
            let of = |octave: usize| {
                let times = (1 << octave) as f32;
                let turn = (SIDE as f32 * BASE * times).round() as usize;
                lattice.at(colour, x * times, y * times, turn) / times
            };
            let noise: f32 = (0..OCTAVES).map(of).sum();
            ((noise + 1.0) / 2.0).clamp(0.0, 1.0) * share
        };
        let grey: f32 = LIGHT.iter().enumerate().map(light).sum();
        Color32::from_gray((grey * 255.0).round() as u8).gamma_multiply(ALPHA)
    };
    ColorImage::new([SIDE, SIDE], (0..SIDE * SIDE).map(grey).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tile_is_grey_and_joins_itself() {
        let tile = tile();
        let mut all = (0..SIDE * SIDE).map(|nth| tile[(nth % SIDE, nth / SIDE)]);
        assert!(all.all(|point| point.a() == 30 && point.r() == point.g() && point.g() == point.b()));
        let step = |one: usize, other: usize| {
            let apart = |row| f32::from(tile[(one, row)].r()) - f32::from(tile[(other, row)].r());
            (0..SIDE).map(|row| apart(row).abs()).sum::<f32>() / SIDE as f32
        };
        let inside: f32 = (0..SIDE - 1).map(|column| step(column, column + 1)).sum::<f32>() / (SIDE - 1) as f32;
        assert!(step(SIDE - 1, 0) < inside * 1.5, "its last column goes with its first");
    }
}
