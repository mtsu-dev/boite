//! How a voice sounds, as bars: its low tones in the middle, the high ones at both ends.

use super::tape::Tape;
use crate::voice::sound::RATE;
use egui::{Color32, Rect, Ui, pos2, vec2};
use std::{array, f32::consts::TAU, time::Duration};

const BAR: f32 = 3.0;
const GAP: f32 = 2.0;
/// A voice is between these two tones. The bands part them as an ear does.
const LOW: f32 = 90.0;
const HIGH: f32 = 5200.0;
/// How many samples are looked at, and what each of their tones is wide.
const SIZE: usize = 512;
const TONE: f32 = RATE as f32 / SIZE as f32;
/// What a tone has to reach to show, and to fill its bar, in decibels.
const FAINT: f32 = -88.0;
const FULL: f32 = -28.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Moves {
    /// With what is heard.
    Voice,
    /// By itself, while something else is awaited.
    Alone,
    /// Down to its rest.
    Rests,
}

#[derive(Default)]
pub struct Spectrum {
    tones: Vec<f32>,
    bars: Vec<f32>,
}

impl Spectrum {
    /// Draws it, and asks for the next frame as long as it moves.
    pub fn show(&mut self, ui: &Ui, place: Rect, moves: Moves, tape: &Tape, ink: Color32) {
        let count = (((place.width() + GAP) / (BAR + GAP)) as usize).max(5);
        let half = count.div_ceil(2);
        let (time, passed) = ui.input(|input| (input.time, input.stable_dt.min(0.1) * 60.0));
        let levels = match moves {
            Moves::Voice => self.bands(half, &tape.last(), passed),
            Moves::Alone => (0..half).map(|band| wave(time, band)).collect(),
            Moves::Rests => vec![0.0; half],
        };
        self.bars.resize(count, 0.0);
        let middle = (count - 1) as f32 / 2.0;
        let left = place.center().x - (count as f32 * (BAR + GAP) - GAP) / 2.0;
        for (nth, bar) in self.bars.iter_mut().enumerate() {
            let away = (nth as f32 - middle).abs() / middle;
            let to = levels[(away * (half - 1) as f32).round() as usize];
            // Quick to rise and slower to fall, as a meter is.
            let stays = if to > *bar { 0.4_f32 } else { 0.84 };
            *bar = to + (*bar - to) * stays.powf(passed);
            let size = vec2(BAR, (*bar * place.height()).max(BAR));
            let at = pos2(left + nth as f32 * (BAR + GAP) + BAR / 2.0, place.center().y);
            let ink = ink.gamma_multiply(1.0 - away / 2.0);
            ui.painter().rect_filled(Rect::from_center_size(at, size), BAR / 2.0, ink);
        }
        match moves {
            Moves::Alone => ui.ctx().request_repaint_after(Duration::from_millis(50)),
            Moves::Rests if self.bars.iter().all(|bar| *bar < 0.01) => {}
            Moves::Voice | Moves::Rests => ui.ctx().request_repaint(),
        }
    }

    /// How strong each band is, from 0 to 1.
    fn bands(&mut self, count: usize, samples: &[f32; SIZE], passed: f32) -> Vec<f32> {
        let now = tones(samples);
        self.tones.resize(now.len(), 0.0);
        let stays = 0.6_f32.powf(passed);
        self.tones.iter_mut().zip(now).for_each(|(tone, now)| *tone = now + (*tone - now) * stays);
        let edge = |band: usize| LOW * (HIGH / LOW).powf(band as f32 / count as f32) / TONE;
        let level = |band| {
            let from = (edge(band) as usize).max(1);
            let within = &self.tones[from..(edge(band + 1).ceil() as usize).max(from + 1)];
            let full = |tone: &f32| ((20.0 * tone.max(1e-9).log10() - FAINT) / (FULL - FAINT)).clamp(0.0, 1.0);
            let mean = within.iter().map(full).sum::<f32>() / within.len() as f32;
            // The high tones of a voice are weaker: this much more keeps them in sight.
            (mean * (1.0 + 0.6 * band as f32 / count as f32)).powf(1.5).min(1.0)
        };
        (0..count).map(level).collect()
    }
}

fn wave(time: f64, band: usize) -> f32 {
    0.27 + 0.11 * (time / 0.21 - band as f64 * 0.7).sin() as f32
}

/// How strong each tone is, by the Fourier transform. A Blackman window keeps one from spilling over the others.
fn tones(samples: &[f32; SIZE]) -> [f32; SIZE / 2] {
    let bits = usize::BITS - SIZE.trailing_zeros();
    let mut at: [(f32, f32); SIZE] = array::from_fn(|n| {
        let from = n.reverse_bits() >> bits;
        let turn = TAU * from as f32 / SIZE as f32;
        (samples[from] * (0.42 - 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos()), 0.0)
    });
    let mut wide = 2;
    while wide <= SIZE {
        for group in at.chunks_exact_mut(wide) {
            let (left, right) = group.split_at_mut(wide / 2);
            for (nth, (one, other)) in left.iter_mut().zip(right).enumerate() {
                let (sin, cos) = (-TAU * nth as f32 / wide as f32).sin_cos();
                let turned = (other.0 * cos - other.1 * sin, other.0 * sin + other.1 * cos);
                *other = (one.0 - turned.0, one.1 - turned.1);
                *one = (one.0 + turned.0, one.1 + turned.1);
            }
        }
        wide *= 2;
    }
    array::from_fn(|n| at[n].0.hypot(at[n].1) / SIZE as f32)
}

#[cfg(test)]
mod tests {
    use super::{RATE, SIZE, Spectrum, tones};
    use std::{array, f32::consts::TAU};

    fn tone(hertz: f32, level: f32) -> [f32; SIZE] {
        array::from_fn(|n| level * (TAU * hertz * n as f32 / RATE as f32).sin())
    }

    #[test]
    fn a_tone_shows_in_its_band_alone() {
        let strongest = |all: &[f32]| (0..all.len()).max_by(|one, other| all[*one].total_cmp(&all[*other]));
        assert_eq!(strongest(&tones(&tone(1000.0, 0.5))), Some(32));
        for (hertz, band) in [(100.0, 0), (1000.0, 8), (4500.0, 13)] {
            let bands = Spectrum::default().bands(14, &tone(hertz, 0.05), 10.0);
            assert_eq!(strongest(&bands), Some(band), "{hertz} Hz in {bands:?}");
            assert!(bands.iter().enumerate().all(|(nth, level)| nth.abs_diff(band) < 3 || *level < 0.1), "{bands:?}");
        }
        assert!(Spectrum::default().bands(14, &[0.0; SIZE], 1.0).iter().all(|level| *level == 0.0));
    }
}
