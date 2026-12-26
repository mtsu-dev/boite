//! Sound as numbers: brought to the rate the core listens at, measured, and put in the file it is sent in.

use base64::{Engine, engine::general_purpose::STANDARD};

/// What the core listens at.
pub const RATE: u32 = 16_000;
/// How far around a sample the resampler looks, in periods of the highest tone it lets through.
const REACH: f64 = 8.0;
/// The share of the band that is kept: what is between it and the edge is where the filter closes.
const BAND: f64 = 0.9;

/// Brings sound of any rate to [`RATE`], piece after piece.
pub struct Resampler {
    /// How many samples go by for one that comes out.
    step: f64,
    /// Where the next one is among those that are kept.
    at: f64,
    kept: Vec<f32>,
}

impl Resampler {
    pub fn from(rate: u32) -> Self {
        Self { step: f64::from(rate.max(1)) / f64::from(RATE), at: 0.0, kept: Vec::new() }
    }

    /// Each one that comes out is what is around it, weighed by a sinc that a Hann window ends.
    pub fn push(&mut self, piece: &[f32], out: &mut Vec<i16>) {
        self.kept.extend_from_slice(piece);
        // Without the filter, a tone too high for the new rate would come back as one that nobody said.
        let band = BAND / self.step.max(1.0);
        let reach = REACH / band;
        while self.at + reach < self.kept.len() as f64 {
            let first = (self.at - reach).ceil().max(0.0) as usize;
            let around = self.kept[first..=(self.at + reach) as usize].iter().zip(first..);
            let sum: f64 = around.map(|(sample, n)| f64::from(*sample) * weight((n as f64 - self.at) * band)).sum();
            out.push((sum * band * 32767.0).clamp(-32768.0, 32767.0) as i16);
            self.at += self.step;
        }
        let past = (self.at - reach).max(0.0) as usize;
        self.kept.drain(..past);
        self.at -= past as f64;
    }
}

fn weight(x: f64) -> f64 {
    let turn = std::f64::consts::PI * x;
    let sinc = if turn.abs() < 1e-9 { 1.0 } else { turn.sin() / turn };
    sinc * (0.5 + 0.5 * (turn / REACH).cos())
}

/// How loud it is, from 0 to 1.
pub fn loudness(samples: impl ExactSizeIterator<Item = f32>) -> f32 {
    let count = samples.len().max(1) as f32;
    (samples.map(|one| one * one).sum::<f32>() / count).sqrt()
}

/// The WAV file of these samples, in base64.
pub fn wav(samples: &[i16]) -> String {
    let size = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend(b"RIFF");
    file.extend((size + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    // Plain numbers, of one voice.
    file.extend([1_u16, 1].iter().flat_map(|one| one.to_le_bytes()));
    file.extend([RATE, RATE * 2].iter().flat_map(|one| one.to_le_bytes()));
    file.extend([2_u16, 16].iter().flat_map(|one| one.to_le_bytes()));
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|one| one.to_le_bytes()));
    STANDARD.encode(file)
}

/// The sound of a WAV file of 16 bits, as a test has it.
pub struct Clip {
    pub rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
}

impl Clip {
    pub fn read(file: &[u8]) -> Option<Self> {
        let channels = u16::from_le_bytes(file.get(22..24)?.try_into().ok()?);
        let rate = u32::from_le_bytes(file.get(24..28)?.try_into().ok()?);
        let samples = file.get(44..)?.as_chunks().0.iter().map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0);
        Some(Self { rate, channels: channels.into(), samples: samples.collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::{Clip, RATE, Resampler, loudness, wav};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::f64::consts::TAU;

    /// A second of a tone, taken at this rate and brought to the core's in pieces of 10 ms.
    fn heard(rate: u32, tone: f64) -> Vec<f32> {
        let said = (0..rate).map(|n| (0.5 * (TAU * tone * f64::from(n) / f64::from(rate)).sin()) as f32);
        let (mut to, mut out) = (Resampler::from(rate), Vec::new());
        said.collect::<Vec<_>>().chunks(rate as usize / 100).for_each(|piece| to.push(piece, &mut out));
        out.into_iter().map(|one| f32::from(one) / 32768.0).collect()
    }

    #[test]
    fn a_tone_is_the_same_at_every_rate_and_one_too_high_is_gone() {
        for rate in [8_000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000, 192_000] {
            let out = heard(rate, 440.0);
            let lost = RATE as usize - out.len();
            assert!(lost < 40, "{rate} Hz loses {lost} samples");
            let far = out.iter().enumerate().skip(100).map(|(n, one)| {
                let said = 0.5 * (TAU * 440.0 * n as f64 / f64::from(RATE)).sin() as f32;
                (one - said).abs()
            });
            let far = far.fold(0.0, f32::max);
            assert!(far < 0.01, "{rate} Hz is {far} away from the tone");
        }
        for (rate, tone) in [(44_100, 9_500.0), (48_000, 12_000.0), (96_000, 20_000.0)] {
            let left = loudness(heard(rate, tone)[100..].iter().copied());
            assert!(left < 0.004, "{tone} Hz at {rate} Hz leaves {left}");
        }
    }

    #[test]
    fn a_file_says_what_was_put_in_it() {
        let file = STANDARD.decode(wav(&[0, 16_384, -32_768])).unwrap();
        assert_eq!((file.len(), &file[..4], &file[8..16]), (50, &b"RIFF"[..], &b"WAVEfmt "[..]));
        let clip = Clip::read(&file).unwrap();
        assert_eq!((clip.rate, clip.channels, &clip.samples[..]), (RATE, 1, &[0.0, 0.5, -1.0][..]));
    }
}
