//! What a crack sounds like: one of the six in a file, never the same twice in a row. The speakers are open only while
//! the rope is out, and a computer that has none hears nothing.

use crate::{
    backdrop::Chance,
    shown::sound::{Out, Reading, stretch},
    tasks,
};
use std::{
    collections::VecDeque,
    sync::mpsc::{Sender, channel},
};
use web_time::{SystemTime, UNIX_EPOCH};

const CRACKS: usize = 6;
const LOUD: f32 = 0.35;
/// Each is a little higher or lower.
const OFF: f64 = 0.03;

/// The way to what makes the noise. It is over when this goes.
pub struct Crack(Sender<()>);

impl Crack {
    pub fn new() -> Self {
        let (asks, asked) = channel();
        let noise = move || {
            let (rate, all) = whole();
            let mut out = Out::open();
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let (mut chance, mut last) = (Chance(now.subsec_nanos()), None);
            while let Ok(()) = asked.recv() {
                // The speakers it had went, for others.
                if out.as_ref().is_none_or(Out::is_lost) {
                    out = Out::open();
                }
                let Some(out) = &mut out else { continue };
                let one = &all[slice(all.len(), pick(&mut last, chance.next()))];
                let mut sound = VecDeque::new();
                let by = f64::from(rate) / out.rate * chance.within(1.0 - OFF, 1.0 + OFF);
                stretch(one, by, &mut 0.0, &mut sound);
                out.pass();
                out.ahead.lock().mix(sound, LOUD);
            }
        };
        let _ = tasks::apart("cracks", noise);
        Self(asks)
    }

    pub fn sounds(&self) {
        let _ = self.0.send(());
    }
}

/// All six, one after the other.
fn whole() -> (u32, Vec<[f32; 2]>) {
    let (mut rate, mut all) = (48_000, Vec::new());
    let mut reading = Reading::of(include_bytes!("cracks.mp3").to_vec());
    while let Some((of, piece)) = reading.as_mut().and_then(Reading::next) {
        rate = of;
        all.extend(piece);
    }
    (rate, all)
}

fn slice(long: usize, nth: usize) -> std::ops::Range<usize> {
    long / CRACKS * nth..long / CRACKS * (nth + 1)
}

fn pick(last: &mut Option<usize>, roll: f64) -> usize {
    let nth = ((roll * CRACKS as f64) as usize).min(CRACKS - 1);
    let nth = if *last == Some(nth) { (nth + 1) % CRACKS } else { nth };
    *last = Some(nth);
    nth
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_of_the_six_is_heard_and_none_twice_in_a_row() {
        let (rate, all) = whole();
        for nth in 0..CRACKS {
            let one = &all[slice(all.len(), nth)];
            let loudest = one.iter().map(|[left, _]| left.abs()).fold(0.0, f32::max);
            assert!(loudest > 0.1, "the crack {nth} is silent");
            assert!(one.len() as f64 / f64::from(rate) > 0.1);
        }
        let mut last = None;
        let picked = [0.0, 0.0, 0.99, 0.99].map(|roll| pick(&mut last, roll));
        assert_eq!(picked, [0, 1, 5, 0]);
    }
}
