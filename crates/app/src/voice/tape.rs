//! What a person said so far. The microphone writes it from its own thread while the window reads it.

use super::{
    heard::{Piece, Trouble},
    sound::{RATE, Resampler, loudness, wav},
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Two minutes: the core takes no more.
const MOST: usize = 120 * RATE as usize;
/// What a model hears at once of a recording that it writes down while it is made, and the least of it.
const PIECE: usize = RATE as usize;
const LEAST: usize = PIECE / 10;
/// Nobody says anything in less than this.
const WORD: usize = PIECE / 5;
/// Louder than this is a voice. Nothing makes a weak one stronger here, as a browser does.
const VOICE: f32 = 0.004;
/// A cut is made in the quietest moment of this length: it goes through no word.
const MOMENT: usize = PIECE / 10;

#[derive(Clone, Default)]
pub struct Tape(Arc<Mutex<Said>>);

#[derive(Default)]
struct Said {
    samples: Vec<i16>,
    resampler: Option<Resampler>,
    /// Until when someone spoke: zero while nobody did.
    voice: usize,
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
        let Said { samples, resampler, voice, trouble } = &mut *said;
        match heard {
            Err(why) => *trouble = Some(why),
            Ok(piece) => {
                let before = samples.len();
                resampler.get_or_insert_with(|| Resampler::from(piece.rate)).push(&piece.samples, samples);
                samples.truncate(MOST);
                if loud(&samples[before..]) > VOICE {
                    *voice = samples.len();
                }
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

    /// Someone spoke after this sample, for long enough to be understood.
    pub fn has_voice_after(&self, from: usize) -> bool {
        self.said().voice >= from + WORD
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

    /// The file of what was said from one sample on, when someone spoke after another one. Then how far it goes, and
    /// whether it was cut there: a model takes so many seconds at once.
    pub fn said_since(&self, from: usize, heard: usize, seconds: usize) -> Option<(String, usize, bool)> {
        let said = self.said();
        let samples = said.samples.get(from..).filter(|samples| samples.len() >= RATE as usize * 2 / 5)?;
        let most = seconds * RATE as usize;
        let cut = samples.len() > most;
        let to = if cut { most / 2 + quietest(&samples[most / 2..most]) } else { samples.len() };
        (said.voice > heard).then(|| (wav(&samples[..to]), from + to, cut))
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

    /// The file of all of it from a sample on, when someone spoke.
    pub fn whole(&self, from: usize) -> Option<String> {
        let said = self.said();
        said.has_voice().then(|| wav(&said.samples[from..]))
    }
}

impl Said {
    const fn has_voice(&self) -> bool {
        self.voice > 0 && self.samples.len() >= WORD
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

fn loud(samples: &[i16]) -> f32 {
    loudness(samples.iter().copied().map(level))
}

/// The middle of the quietest moment.
fn quietest(samples: &[i16]) -> usize {
    let moments = samples.as_chunks::<MOMENT>().0.iter().map(|moment| loud(moment)).enumerate();
    let least = moments.min_by(|(_, one), (_, other)| one.total_cmp(other));
    least.map_or(samples.len(), |(nth, _)| nth * MOMENT + MOMENT / 2)
}

fn level(one: i16) -> f32 {
    f32::from(one) / 32768.0
}

#[cfg(test)]
mod tests {
    use super::{LEAST, RATE, Tape, Turning, WORD};
    use crate::voice::heard::{Piece, Trouble};

    /// Half a second at this level.
    fn piece(level: f32) -> Piece {
        Piece { rate: RATE, samples: (0..RATE / 2).map(|n| if n % 40 < 20 { level } else { -level }).collect() }
    }

    #[test]
    fn a_preview_is_of_a_voice_that_nobody_heard_yet() {
        let tape = Tape::default();
        assert!(tape.turning() == Turning::Waits);
        tape.put(Ok(piece(0.001)));
        let hears = |from, heard| tape.said_since(from, heard, 4).map(|(_, to, cut)| (to, cut));
        assert!(hears(0, 0).is_none() && tape.whole(0).is_none());
        tape.put(Ok(piece(0.05)));
        let (to, cut) = hears(0, 0).expect("someone spoke");
        assert!(!cut && tape.said().voice == to);
        // The core refuses what is shorter than a word.
        assert!(tape.has_voice_after(to - WORD) && !tape.has_voice_after(to - WORD + 1));
        // What follows is silence.
        tape.put(Ok(piece(0.0)));
        assert!(hears(0, to).is_none() && tape.whole(0).is_some());
        assert_eq!(tape.seconds(), 1);
    }

    #[test]
    fn what_is_longer_than_a_model_takes_is_cut_where_nobody_speaks() {
        let tape = Tape::default();
        for nth in 0..12 {
            tape.put(Ok(piece(if nth == 1 || nth == 6 { 0.001 } else { 0.05 })));
        }
        // The seventh half second is silent: the other silence is too near the beginning.
        let (_, to, cut) = tape.said_since(0, 0, 4).expect("a piece");
        assert!(cut && (48_000..56_000).contains(&to), "{to}");
        let (_, end, cut) = tape.said_since(to, to, 4).expect("the rest");
        assert!(!cut && end == tape.said().voice);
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
        assert!(tape.whole(0).is_some());
    }
}
