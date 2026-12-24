//! What is on the face of a robot: its cheeks, its eyes, its mouth and what it wears on them.

use super::{Brush, Mood, Pair, Rig};
use crate::{robots::Robot, theme::robot as ink};
use egui::Color32;
use vello_cpu::kurbo::Affine;

/// The left one of two, and the right one.
const SIDES: [f64; 2] = [-1.0, 1.0];
const HEART: &str = "M0 4.4l-5.2 -5.2a3 3 0 0 1 5.2 -3.4a3 3 0 0 1 5.2 3.4Z";

impl Brush {
    pub(super) fn features(&mut self, robot: Robot, rig: &Rig, mood: Mood) {
        for side in SIDES {
            self.cheek(robot.cheeks, rig, side);
        }
        let eyes = match mood {
            Mood::Awake => robot.eyes,
            Mood::Asleep => 6,
            Mood::Dizzy => 14,
        };
        if eyes == 11 {
            let (wide, tall) = (rig.apart + 5.5 * rig.scale, 3.0 * rig.scale);
            self.tile(self.ink, [32.0 - wide, rig.eyes - tall, 2.0 * wide, 2.0 * tall], tall);
        } else {
            for side in SIDES {
                self.part((32.0 + side * rig.apart, rig.eyes), rig.scale, |brush| brush.eye(eyes, side));
            }
        }
        self.part((32.0, rig.mouth), rig.scale, |brush| brush.mouth(robot.mouth));
        self.gear(robot.gear, rig);
    }

    /// Draws a part around a place, at the size of the head.
    fn part(&mut self, at: Pair, scale: f64, draw: impl FnOnce(&mut Self)) {
        self.within(Affine::translate(at) * Affine::scale(scale), draw);
    }

    fn cheek(&mut self, style: u8, rig: &Rig, side: f64) {
        let at = (32.0 + side * rig.cheek, rig.cheeks);
        let freckle = if self.lit { ink::LED.gamma_multiply(0.6) } else { self.base.lerp_to_gamma(ink::INK, 0.55) };
        match style {
            1 => self.oval(ink::BLUSH.gamma_multiply(0.5), at, (3.6 * rig.scale, 2.2 * rig.scale)),
            2 => self.part(at, rig.scale, |brush| {
                for at in [(-2.2, -0.6), (0.0, 0.8), (2.2, -0.6)] {
                    brush.dot(freckle, at, 0.9);
                }
            }),
            3 => self.part((at.0, at.1 - 1.0), rig.scale * 0.55, |brush| brush.path(ink::BLUSH, HEART)),
            _ => {}
        }
    }

    fn eye(&mut self, style: u8, side: f64) {
        let (dark, light, left) = (self.ink, self.light, side < 0.0);
        match style {
            0 => self.round_eye((4.2, 6.2), &[((1.4, -2.6), (1.5, 2.0))]),
            8 if left => self.round_eye((4.2, 6.2), &[((1.4, -2.6), (1.5, 2.0))]),
            1 => self.round_eye((4.2, 6.2), &[((1.0, -3.8), (1.6, 1.6)), ((-1.4, 2.4), (0.9, 0.9))]),
            2 => self.dot(dark, (0.0, 0.0), 3.3),
            3 => self.tile(dark, [-2.7, -5.0, 5.4, 10.0], 2.7),
            4 => {
                self.ringed(6.0);
                self.dot(dark, (0.6, 1.0), 2.7);
                self.dot(light, (1.7, -0.2), 0.9);
            }
            5 | 8 => self.line(dark, 2.8, "M-5 1.5q5 -7 10 0"),
            6 => self.line(dark, 2.4, "M-5 -0.5q5 4.5 10 0"),
            7 => {
                self.ringed(if left { 4.8 } else { 5.5 });
                self.dot(dark, (1.7, -1.6), 2.5);
            }
            9 => self.path(dark, "M0 -6.4l2.1 4.5 4.9 .6 -3.6 3.3 1 4.9 -4.4 -2.4 -4.4 2.4 1 -4.9 -3.6 -3.3 4.9 -.6Z"),
            10 => self.path(ink::BLUSH, HEART),
            12 => self.round_eye((4.8, 7.0), &[((1.5, -2.8), (2.1, 2.1)), ((-1.6, 2.8), (1.0, 1.0))]),
            13 => {
                self.dot(dark, (0.0, 1.0), 3.2);
                self.line(dark, 2.2, if left { "M-4.5 -7.5L4.5 -5" } else { "M-4.5 -5L4.5 -7.5" });
            }
            14 => self.line(dark, 2.4, "M-3.4 -3.4l6.8 6.8M3.4 -3.4l-6.8 6.8"),
            15 => self.line(dark, 2.6, "M-4.5 0.5h9"),
            _ => {}
        }
    }

    /// An eye that is all dark, and where it shines.
    fn round_eye(&mut self, size: Pair, shines: &[(Pair, Pair)]) {
        self.oval(self.ink, (0.0, 0.0), size);
        shines.iter().for_each(|(at, size)| self.oval(self.light, *at, *size));
    }

    /// The white of an eye.
    fn ringed(&mut self, round: f64) {
        self.dot(self.ink, (0.0, 0.0), round + 0.55);
        self.dot(self.light, (0.0, 0.0), round - 0.55);
    }

    fn mouth(&mut self, style: u8) {
        let (dark, tongue) = (self.ink, ink::BLUSH);
        match style {
            1 => self.line(dark, 2.4, "M-10 0Q0 10 10 0"),
            2 => self.line(dark, 2.2, "M-4 1q4 3 8 0"),
            3 => {
                self.path(dark, "M-11 -1Q0 12 11 -1Z");
                self.path(tongue, "M-5 4Q0 8 5 4Z");
            }
            4 => self.oval(dark, (0.0, 4.0), (3.4, 4.0)),
            5 => self.line(dark, 2.2, "M-6 1q3 3 6 0q3 3 6 0"),
            6 => self.line(dark, 2.2, "M-5 2Q2 6 8 0"),
            7 => {
                self.line(dark, 2.4, "M-8 0Q0 8 8 0");
                self.oval(tongue, (3.0, 4.6), (2.6, 2.2));
            }
            8 => self.line(dark, 2.4, "M-4 2h8"),
            9 => {
                self.line(dark, 2.4, "M-8 0Q0 8 8 0");
                self.path(self.light, "M2 3.2L3.6 6.6L5.2 2.4Z");
            }
            10 => {
                self.oval(dark, (2.0, 3.0), (3.8, 4.6));
                self.oval(tongue, (2.0, 4.6), (2.2, 2.3));
            }
            11 => {
                self.tile(dark, [-7.55, -1.55, 15.1, 8.1], 3.55);
                self.tile(self.light, [-6.45, -0.45, 12.9, 5.9], 2.45);
                self.line(dark, 1.1, "M-7 2.5h14M-2.3 -1v7M2.3 -1v7");
            }
            _ => {}
        }
    }

    fn gear(&mut self, style: u8, rig: &Rig) {
        let apart = rig.apart / rig.scale;
        let rims = if self.lit { ink::LED } else { ink::INK };
        match style {
            1 => self.part((32.0, rig.eyes), rig.scale, |brush| {
                for side in SIDES {
                    brush.lens(rims, side * apart);
                }
                brush.line(rims, 1.8, &format!("M{} -0.5Q0 -3 {} -0.5", 7.4 - apart, apart - 7.4));
            }),
            2 => self.part((32.0, rig.eyes), rig.scale, |brush| brush.shades(rims, apart)),
            3 => self.part((32.0 + rig.apart, rig.eyes), rig.scale, |brush| {
                brush.lens(rims, 0.0);
                brush.line(ink::HALO, 1.4, "M5.6 4.8Q9 12 6 18");
            }),
            4 => {
                let at = Affine::translate((32.0 - rig.cheek, rig.cheeks - 1.5));
                let turned = at * Affine::rotate((-28.0_f64).to_radians()) * Affine::scale(rig.scale);
                self.within(turned, |brush| {
                    brush.tile(ink::BANDAGE, [-5.0, -2.0, 10.0, 4.0], 2.0);
                    brush.tile(ink::BANDAGE_PAD, [-1.6, -2.0, 3.2, 4.0], 0.0);
                });
            }
            _ => {}
        }
    }

    fn lens(&mut self, rim: Color32, at: f64) {
        self.dot(ink::SHINE.gamma_multiply(0.14), (at, 0.0), 7.4);
        self.stroke(rim, 2.0, &vello_cpu::kurbo::Circle::new((at, 0.0), 7.4));
    }

    /// On a screen, they light up as the eyes that they cover.
    fn shades(&mut self, rims: Color32, apart: f64) {
        let (glass, glint) = if self.lit {
            (ink::LED.gamma_multiply(0.9), ink::SCREEN)
        } else {
            (ink::INK.gamma_multiply(0.88), ink::SHINE)
        };
        for side in SIDES {
            self.tile(glass, [side * apart - 7.0, -5.0, 14.0, 10.0], 4.0);
        }
        self.line(rims, 2.0, &format!("M{} -2h{}", 7.0 - apart, 2.0 * apart - 14.0));
        for side in SIDES {
            self.line(glint.gamma_multiply(0.7), 1.4, &format!("M{} -2.5l3 -1.5", side * apart - 4.0));
        }
    }
}
