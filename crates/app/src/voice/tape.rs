//! What a person said so far. The microphone writes it from its own thread while the window reads it.

use super::{
    microphone::{Piece, Trouble},
    sound::{RATE, Resampler, loudness, wav},
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Two minutes: the core takes no more.
const MOST: usize = 120 * RATE as usize;
/// What a model hears at once of a recording that it writes down while it is made, and the least of it.
const PIECE: usize = RATE as usize;
const LEAST: usize = PIECE / 10;
/// Louder than this is a voice. Nothing makes a weak one stronger here, as a browser does.
const VOICE: f32 = 0.004;

#[derive(Clone, Default)]
pub struct Tape(Arc<Mutex<Said>>);

#[derive(Default)]
struct Said {
    samples: Vec<i16>,
    resampler: Option<Resampler>,
    /// Someone spoke, and did since the last preview.
    voice: bool,
    fresh: bool,
    trouble: Option<Trouble>,
}

/// How far it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Turning {
    /// Nothing was heard yet, not even silence.
    Waits,
    Runs,
    /// There is no room for more.
    Full,
    /// The microphone does not open, or went away.
    Broken(Trouble),
}

impl Tape {
    fn said(&self) -> MutexGuard<'_, Said> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes a piece down, or why there is no more of them.
    pub fn put(&self, heard: Result<Piece, Trouble>) -> Turning {
        let mut said = self.said();
        let Said { samples, resampler, voice, fresh, trouble } = &mut *said;
        match heard {
            Err(why) => *trouble = Some(why),
            Ok(piece) => {
                let before = samples.len();
                resampler.get_or_insert_with(|| Resampler::from(piece.rate)).push(&piece.samples, samples);
                samples.truncate(MOST);
                let loud = loudness(samples[before..].iter().copied().map(level)) > VOICE;
                (*voice, *fresh) = (*voice || loud, *fresh || loud);
            }
        }
        said.turning()
    }

    pub fn turning(&self) -> Turning {
        self.said().turning()
    }

    /// Someone spoke, for long enough to be understood.
    pub fn has_voice(&self) -> bool {
        self.said().has_voice()
    }

    pub fn seconds(&self) -> usize {
        self.lasts() / 1000
    }

    /// In milliseconds.
    pub fn lasts(&self) -> usize {
        self.said().samples.len() * 1000 / RATE as usize
    }

    /// The last of them, for who shows how it sounds.
    pub fn last<const N: usize>(&self) -> [f32; N] {
        let said = self.said();
        let from = said.samples.len().saturating_sub(N);
        let mut last = [0.0; N];
        let start = N - (said.samples.len() - from);
        last[start..].iter_mut().zip(&said.samples[from..]).for_each(|(to, one)| *to = level(*one));
        last
    }

    /// The file of so many of the last seconds, when someone spoke since the last time.
    pub fn lately(&self, seconds: usize) -> Option<String> {
        let mut said = self.said();
        let enough = said.fresh && said.samples.len() >= RATE as usize * 2 / 5;
        enough.then(|| {
            said.fresh = false;
            wav(&said.samples[said.samples.len().saturating_sub(seconds * RATE as usize)..])
        })
    }

    /// The file of what comes after so many samples, silence too, and how far it goes.
    pub fn piece(&self, from: usize) -> Option<(String, usize)> {
        let said = self.said();
        let to = said.samples.len().min(from + PIECE);
        (to >= from + LEAST).then(|| (wav(&said.samples[from..to]), to))
    }

    /// The file of all that comes after them.
    pub fn rest(&self, from: usize) -> Option<String> {
        let said = self.said();
        said.samples.get(from..).filter(|rest| !rest.is_empty()).map(wav)
    }

    /// The file of all of it, when someone spoke.
    pub fn whole(&self) -> Option<String> {
        let said = self.said();
        said.has_voice().then(|| wav(&said.samples))
    }
}

impl Said {
    const fn has_voice(&self) -> bool {
        self.voice && self.samples.len() >= RATE as usize / 5
    }

    const fn turning(&self) -> Turning {
        match self.trouble {
            Some(trouble) => Turning::Broken(trouble),
            None if self.samples.is_empty() => Turning::Waits,
            None if self.samples.len() >= MOST => Turning::Full,
            None => Turning::Runs,
        }
    }
}

fn level(one: i16) -> f32 {
    f32::from(one) / 32768.0
}

#[cfg(test)]
mod tests {
    use super::{LEAST, RATE, Tape, Turning};
    use crate::voice::microphone::{Piece, Trouble};

    /// Half a second at this level.
    fn piece(level: f32) -> Piece {
        Piece { rate: RATE, samples: (0..RATE / 2).map(|n| if n % 40 < 20 { level } else { -level }).collect() }
    }

    #[test]
    fn a_preview_is_of_a_voice_that_nobody_heard_yet() {
        let tape = Tape::default();
        assert!(tape.turning() == Turning::Waits);
        tape.put(Ok(piece(0.001)));
        assert!(tape.lately(4).is_none() && tape.whole().is_none());
        tape.put(Ok(piece(0.05)));
        assert!(tape.lately(4).is_some());
        // What follows is silence.
        tape.put(Ok(piece(0.0)));
        assert!(tape.lately(4).is_none() && tape.whole().is_some());
        assert_eq!(tape.seconds(), 1);
    }

    #[test]
    fn a_model_that_writes_meanwhile_hears_every_sample_once() {
        let tape = Tape::default();
        assert!((0..3).all(|_| tape.put(Ok(piece(0.0))) == Turning::Runs));
        let far = |from| tape.piece(from).map(|(_, to)| to);
        let end = far(16_000).expect("half a second more");
        assert_eq!([0, end - LEAST, end - LEAST + 1, end].map(far), [Some(16_000), Some(end), None, None]);
        assert!(tape.rest(end - 1).is_some() && tape.rest(end).is_none());
    }

    #[test]
    fn it_ends_after_two_minutes_or_with_its_microphone() {
        let tape = Tape::default();
        let full = (0..300).position(|_| tape.put(Ok(piece(0.1))) == Turning::Full);
        assert_eq!((full, tape.seconds()), (Some(240), 120));
        let tape = Tape::default();
        tape.put(Ok(piece(0.1)));
        assert!(tape.put(Err(Trouble::Unplugged)) == Turning::Broken(Trouble::Unplugged));
        assert!(tape.whole().is_some());
    }
}
