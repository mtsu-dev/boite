//! A piece of metal: what each of its pixels reflects of the room, which is a line of lights.

use crate::backdrop::{
    hue::{PREMIXED, Rgb},
    pen::Sheet,
    sums::{cos, exp, sin},
};
use std::rc::Rc;

const LIGHTS: usize = 1024;
/// Where along the line a light is, how strong it is, and how much of the accent is in it.
const STUDIO: [[f64; 3]; 28] = [
    [0.0, 0.16, 0.29],
    [0.065, 0.76, 0.12],
    [0.107, 0.99, 0.1],
    [0.14, 0.28, 0.45],
    [0.16, 0.05, 0.19],
    [0.24, 0.29, 0.72],
    [0.29, 0.99, 0.12],
    [0.31, 0.95, 0.04],
    [0.327, 0.51, 0.25],
    [0.36, 0.45, 0.24],
    [0.43, 0.97, 0.014],
    [0.463, 1.0, 0.005],
    [0.471, 0.52, 0.45],
    [0.49, 0.18, 0.42],
    [0.503, 0.03, 0.07],
    [0.56, 0.1, 0.08],
    [0.612, 0.18, 0.52],
    [0.624, 0.68, 0.67],
    [0.64, 1.0, 0.064],
    [0.659, 0.98, 0.14],
    [0.687, 0.34, 0.22],
    [0.755, 0.09, 0.14],
    [0.823, 0.41, 0.42],
    [0.846, 0.85, 0.67],
    [0.875, 0.99, 0.0],
    [0.897, 0.59, 0.22],
    [0.98, 0.12, 0.19],
    [1.0, 0.16, 0.29],
];

pub fn studio(silver: impl Fn(f64, f64) -> Rgb) -> Rc<[Rgb]> {
    let of = |at: usize| {
        let at = at as f64 / LIGHTS as f64;
        let next = STUDIO.iter().position(|light| (light[0] * LIGHTS as f64).round() > at * LIGHTS as f64);
        let next = next.unwrap_or(STUDIO.len() - 1).max(1);
        let ([from, a, b], [to, c, d]) = (STUDIO[next - 1], STUDIO[next]);
        let part = (at - from) / (to - from);
        silver(a + (c - a) * part, b + (d - b) * part)
    };
    (0..LIGHTS).map(of).collect()
}

/// One pixel: where it is, what it reflects at rest, and how that goes with the light and with the time.
struct Dot {
    at: usize,
    rest: f32,
    across: f32,
    down: f32,
    eddy: f32,
}

pub struct Metal {
    side: usize,
    dots: Vec<Dot>,
    /// Those of its edge, which stay as they are.
    rim: Vec<usize>,
    lights: Rc<[Rgb]>,
}

fn height(is_star: bool, x: f64, y: f64) -> f64 {
    if !is_star {
        return (1.0 - x * x - y * y).max(0.0).sqrt();
    }
    let z = 0.302 - (x.hypot(0.041) + 0.252) * (y.hypot(0.04) + 0.232);
    if z <= 0.0 {
        return 0.0;
    }
    let bulge = exp(-6.0 * (x * x + y * y));
    let fold = 0.095 * cos(x * 9.0 - y * 2.8) * sin(3.0 * y + 1.0);
    z.sqrt() * (0.28 + 0.26 * bulge + fold) + z * (0.12 + bulge * 0.4)
}

impl Metal {
    pub fn new(radius: usize, is_star: bool, lights: &Rc<[Rgb]>) -> Self {
        const STEP: f64 = 0.012;
        let side = 2 * radius + 2;
        let (mut dots, mut rim) = (Vec::new(), Vec::new());
        let height = |x, y| height(is_star, x, y);
        for at in 0..side * side {
            let on = |nth: usize| (nth as f64 - radius as f64 - 0.5) / radius as f64;
            let (mut x, mut y) = (on(at % side), on(at / side));
            if is_star {
                // Ridges out of the middle catch long strips of light, like folded foil.
                x -= 0.235 * y;
                y += 0.095 * x * x;
            }
            let z = height(x, y);
            if z == 0.0 {
                continue;
            }
            let a = (height(x - STEP, y) - height(x + STEP, y)) / (2.0 * STEP);
            let b = (height(x, y - STEP) - height(x, y + STEP)) / (2.0 * STEP);
            let up = 1.0 / (a * a + b * b + 1.0).sqrt();
            let (u, v, q) = (2.0 * up * a * up, 2.0 * up * b * up, 2.0 * up * up - 1.0);
            let flare = sin(3.43 * u + 1.6 * v - 0.2) * 0.034 + 0.058 * q - 0.032 * u + 0.025 * cos(6.0 * v + 2.0 * u);
            dots.push(Dot {
                at,
                rest: ((0.474 + v * 0.391 + flare) * 1024.0) as f32,
                across: (172.0 * u + q * 59.0) as f32,
                down: (179.0 * q + v * 45.0) as f32,
                eddy: (26.0 * cos(v * 5.4 - 3.1 * u)) as f32,
            });
            if z < if is_star { 0.019 } else { 0.115 } {
                rim.push(at);
            }
        }
        Self { side, dots, rim, lights: lights.clone() }
    }

    /// How it is with the light there.
    pub fn lit(&self, across: f64, down: f64, t: f64) -> Sheet {
        let (across, down, eddy) = (across as f32, down as f32, sin(0.96 * t) as f32);
        let mut pixels = vec![0; self.side * self.side * 4];
        let mut set = |at: usize, light: usize| {
            pixels[at * 4..at * 4 + 3].copy_from_slice(&self.lights[light]);
            pixels[at * 4 + 3] = 255;
        };
        for dot in &self.dots {
            let light = dot.rest + across * dot.across + down * dot.down + eddy * dot.eddy;
            set(dot.at, (light.floor() as i32).rem_euclid(LIGHTS as i32) as usize);
        }
        self.rim.iter().for_each(|at| set(*at, 327));
        Sheet::with(self.side, self.side, pixels, PREMIXED)
    }
}
