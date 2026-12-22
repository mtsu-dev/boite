//! What grows on the head of a robot, or sits on it.

use super::{Brush, Rig};
use crate::{
    robots::{Family, Robot},
    theme::robot as ink,
};
use egui::Color32;
use std::f64::consts::TAU;
use vello_cpu::kurbo::Ellipse;

/// Those that sit in front of the head. The others grow from behind it.
const FRONT: [u8; 6] = [9, 10, 11, 13, 14, 16];

impl Brush {
    /// Draws the top when it is on this side of the head.
    pub(super) fn top(&mut self, robot: Robot, rig: &Rig, front: bool) {
        if FRONT.contains(&robot.top) != front {
            return;
        }
        let (c, deep) = (rig.crown, self.deep);
        match robot.top {
            1 | 2 | 12 => self.antenna(robot.top, c),
            3 => self.line(deep, 2.4, &format!("M32 {}C30 {} 26 {} 23 {}", c + 1.0, c - 6.0, c - 8.0, c - 6.0)),
            // A tall head is near the edge of the disc: what grows straight up begins lower.
            4..=6 => self.plant(robot.top, c.max(15.0)),
            7 => {
                for (x, y, to, up) in [(27.0, 3.0, 25.0, -4.0), (32.0, 2.0, 32.0, -6.0), (37.0, 3.0, 39.0, -4.0)] {
                    self.line(deep, 2.2, &format!("M{x} {}L{to} {}", c + y, c + up));
                }
            }
            8 => self.path(
                deep,
                &format!(
                    "M26 {}C26 {} 34 {} 36 {c}C38 {} 45 {} 41 {}Z",
                    c + 4.0,
                    c - 4.0,
                    c - 5.0,
                    c - 5.0,
                    c - 2.0,
                    c + 5.0
                ),
            ),
            9 => self.bow(c + 1.0),
            10 => self.stroke(ink::HALO, 2.6, &Ellipse::new((32.0, (c - 6.0).max(5.0)), (13.0, 3.2), 0.0)),
            11 => self.headphones(rig),
            13 => self.beanie(rig),
            14 => self.crown(c.max(10.0)),
            15 => self.ears(rig, if robot.family == Family::Capsule { ink::FACE } else { self.base }),
            16 => self.party(c),
            17 => {
                for x in [32.0 - rig.half - 6.0, 32.0 + rig.half - 2.0] {
                    self.tile(deep, [x, rig.side - 7.0, 8.0, 14.0], 4.0);
                }
            }
            _ => {}
        }
    }

    /// One with a light, two of them, or a propeller.
    fn antenna(&mut self, style: u8, c: f64) {
        let (deep, tip) = (self.deep, (c - 8.0).max(6.0));
        match style {
            1 => {
                self.line(deep, 2.4, &format!("M32 {}L32 {}", c + 2.0, tip + 1.0));
                self.dot(ink::BULB, (32.0, tip), 3.4);
            }
            2 => {
                for (root, bend, side, end) in [(26.0, 24.0, 21.0, 18.0), (38.0, 40.0, 43.0, 46.0)] {
                    let stem = format!("M{root} {}C{bend} {} {side} {} {end} {tip}", c + 2.0, c - 4.0, tip + 1.0);
                    self.line(deep, 2.2, &stem);
                    self.dot(ink::HALO, (end, tip), 2.7);
                }
            }
            _ => {
                let hub = (c - 7.0).max(4.0);
                self.line(deep, 2.4, &format!("M32 {}L32 {}", c + 1.0, hub + 1.0));
                self.oval(deep, (24.5, hub), (7.5, 2.2));
                self.oval(ink::HALO, (39.5, hub), (7.5, 2.2));
                self.dot(ink::INK, (32.0, hub), 2.2);
            }
        }
    }

    /// A curl, a flower or two leaves.
    fn plant(&mut self, style: u8, up: f64) {
        let stem = ink::LEAF.lerp_to_gamma(ink::INK, 0.25);
        let at = |down: f64| up + down;
        match style {
            4 => {
                let [a, b, c, d, e] = [1.0, -7.0, -9.0, -4.0, -1.0].map(at);
                self.line(self.deep, 2.2, &format!("M31 {a}C29 {b} 37 {c} 37 {d}C37 {e} 33 {e} 33 {d}"));
            }
            5 => {
                self.line(stem, 2.0, &format!("M32 {}L32 {}", at(1.0), at(-5.0)));
                for petal in 0..5 {
                    let (y, x) = (f64::from(petal) * TAU / 5.0).sin_cos();
                    self.dot(ink::BLUSH, (32.0 + 4.2 * x, at(-8.0) + 4.2 * y), 2.6);
                }
                self.dot(ink::HALO, (32.0, at(-8.0)), 2.2);
            }
            _ => {
                self.line(stem, 2.2, &format!("M32 {}L32 {}", at(2.0), at(-5.0)));
                let [a, b, c, d] = [-4.0, -11.0, -8.0, -2.0].map(at);
                self.path(ink::LEAF, &format!("M32 {a}C27 {b} 21 {c} 22 {a}C25 {d} 29 {d} 32 {a}Z"));
                let [a, b, c, d, e] = [-6.0, -13.0, -11.0, -7.0, -4.0].map(at);
                let light = ink::LEAF.lerp_to_gamma(ink::SHINE, 0.3);
                self.path(light, &format!("M32 {a}C36 {b} 43 {c} 42 {d}C39 {e} 35 {e} 32 {a}Z"));
            }
        }
    }

    fn bow(&mut self, knot: f64) {
        let (up, down) = (knot - 3.6, knot + 3.6);
        for (side, end) in [(26.0, 24.0), (38.0, 40.0)] {
            self.path(ink::BLUSH, &format!("M32 {knot}L{side} {up}Q{end} {knot} {side} {down}Z"));
        }
        self.dot(ink::BLUSH.lerp_to_gamma(ink::INK, 0.2), (32.0, knot), 2.2);
    }

    fn headphones(&mut self, rig: &Rig) {
        let (left, right, side) = (32.0 - rig.half, 32.0 + rig.half, rig.side);
        // A curve goes three quarters of the way to the points that pull it.
        let band = side - (side - rig.crown + 1.5) / 0.75;
        let (from, to) = (left - 1.0, right + 1.0);
        self.line(ink::INK, 3.0, &format!("M{from} {side}C{from} {band} {to} {band} {to} {side}"));
        for (ear, pad) in [(left - 5.5, left - 3.0), (right - 3.5, right)] {
            self.tile(ink::INK, [ear, side - 7.5, 9.0, 15.0], 4.5);
            self.tile(self.deep, [pad, side - 4.5, 3.0, 9.0], 1.5);
        }
    }

    fn beanie(&mut self, rig: &Rig) {
        let (half, brim) = ((rig.half - 2.0).min(20.0), rig.brow);
        let (from, to, low, high) = (32.0 - half, 32.0 + half, brim + 3.0, brim - 10.0);
        self.path(self.deep, &format!("M{from} {low}C{from} {high} {to} {high} {to} {low}Z"));
        self.tile(self.soft, [from - 2.0, brim, half * 2.0 + 4.0, 6.0], 3.0);
        self.dot(self.soft, (32.0, brim - 9.0), 4.0);
    }

    fn crown(&mut self, k: f64) {
        let (low, high, dip, tip) = (k + 3.0, k - 5.0, k - 1.0, k - 7.5);
        let gold = format!("M23 {low}L23 {high}L27.5 {dip}L32 {tip}L36.5 {dip}L41 {high}L41 {low}Z");
        self.path(ink::HALO, &gold);
        self.dot(ink::BLUSH, (32.0, k - 0.5), 1.6);
    }

    fn ears(&mut self, rig: &Rig, fur: Color32) {
        let (c, half) = (rig.crown, rig.half);
        let parts = [(fur, [0.78, 0.6, 0.12], [8.0, -7.0, 3.0]), (ink::BLUSH, [0.62, 0.56, 0.3], [4.0, -3.0, 2.0])];
        for (colour, along, down) in parts {
            for side in [-half, half] {
                let [x1, x2, x3] = along.map(|part| 32.0 + side * part);
                let [y1, y2, y3] = down.map(|by| c + by);
                self.path(colour, &format!("M{x1} {y1}L{x2} {y2}L{x3} {y3}Z"));
            }
        }
    }

    /// A paper hat.
    fn party(&mut self, c: f64) {
        let tip = (c - 14.0).max(2.0);
        self.path(ink::HALO, &format!("M25 {}L34 {tip}L40 {}Z", c + 3.0, c + 2.0));
        self.line(ink::BLUSH, 2.2, &format!("M27.8 {}L37.6 {}M30.6 {}L35.8 {}", c - 1.6, c - 2.6, c - 6.4, c - 7.0));
        self.dot(ink::BLUSH, (34.0, tip), 2.4);
    }
}
