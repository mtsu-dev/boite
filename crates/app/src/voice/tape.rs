//! What a person said so far. The microphone writes it from its own thread while the window reads it.

use super::{
    heard::{Piece, Trouble},
    sound::{RATE, Resampler, loudness, wav},
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Two minutes: the core takes no more at once. A note ends there, and a microphone that nobody speaks into is closed
/// after as long.
const MOST: usize = 120 * RATE as usize;
/// A longer recording has its last hearing in parts of this length at most, and of this one when nobody speaks.
pub(super) const PART: usize = 100 * RATE as usize;
pub(super) const PAUSED: usize = 30 * RATE as usize;
/// What a model hears at once of a recording that it writes down while it is made, and the least of it.
pub(super) const PIECE: usize = RATE as usize;
const LEAST: usize = PIECE / 10;
/// As much is kept for a model that gives no words: then the microphone closes, and it can be listened to again.
const HELD: usize = 600 * RATE as usize;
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
    /// How many came before those: nobody listens to them again.
    gone: usize,
    /// It goes as it is, in one piece.
    note: bool,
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
    /// There is no room for more, or nobody speaks any longer.
    Full,
    /// The microphone does not open, or went away.
    Broken(Trouble),
}

impl Tape {
    pub fn new(note: bool) -> Self {
        Self(Arc::new(Mutex::new(Said { note, ..Said::default() })))
    }

    fn said(&self) -> MutexGuard<'_, Said> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes a piece down, or why there is no more of them.
    pub fn put(&self, heard: Result<Piece, Trouble>) -> Turning {
        let mut said = self.said();
        let Said { samples, gone, note, resampler, voice, trouble } = &mut *said;
        match heard {
            Err(why) => *trouble = Some(why),
            Ok(piece) => {
                let before = samples.len();
                resampler.get_or_insert_with(|| Resampler::from(piece.rate)).push(&piece.samples, samples);
                samples.truncate(if *note { MOST } else { usize::MAX });
                if loud(&samples[before..]) > VOICE {
                    *voice = *gone + samples.len();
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
        self.said().end() * 1000 / RATE as usize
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
        let samples = Some(said.after(from)).filter(|samples| samples.len() >= RATE as usize * 2 / 5)?;
        let most = seconds * RATE as usize;
        let cut = samples.len() > most;
        let to = if cut { half(&samples[..most]) } else { samples.len() };
        (said.voice > heard).then(|| (wav(&samples[..to]), from + to, cut))
    }

    /// The file of what comes after so many samples, silence too, and how far it goes.
    pub fn piece(&self, from: usize) -> Option<(String, usize)> {
        let said = self.said();
        let samples = said.after(from);
        let long = samples.len().min(PIECE);
        (long >= LEAST).then(|| (wav(&samples[..long]), from + long))
    }

    /// The file of the first part of what comes after so many samples once there are at least `least`, and how far it
    /// goes: to the last of these cuts, or else through no word.
    pub fn part(&self, from: usize, least: usize, cuts: impl Iterator<Item = usize>) -> Option<(String, usize)> {
        let said = self.said();
        let samples = Some(said.after(from)).filter(|samples| samples.len() >= least)?;
        let most = PART.min(samples.len());
        let to = cuts.map(|cut| cut.saturating_sub(from)).filter(|cut| (1..=most).contains(cut)).max();
        let to = to.or_else(|| samples.get(..PART).map(half))?;
        Some((wav(&samples[..to]), from + to))
    }

    /// Whether nobody spoke in the last moment before this sample.
    pub fn rests_at(&self, to: usize) -> bool {
        loud(&self.said().after(to.saturating_sub(MOMENT))[..MOMENT]) <= VOICE
    }

    /// Lets go of what comes before this sample.
    pub fn forget(&self, to: usize) {
        let mut said = self.said();
        let long = to.saturating_sub(said.gone).min(said.samples.len());
        said.samples.drain(..long);
        said.gone += long;
    }

    /// How many samples there were so far.
    pub fn end(&self) -> usize {
        self.said().end()
    }

    /// The file of all that comes after them.
    pub fn rest(&self, from: usize) -> Option<String> {
        let said = self.said();
        Some(said.after(from)).filter(|rest| !rest.is_empty()).map(wav)
    }

    /// The file of all of it from a sample on, when someone spoke.
    pub fn whole(&self, from: usize) -> Option<String> {
        let said = self.said();
        said.has_voice().then(|| wav(said.after(from)))
    }
}

impl Said {
    const fn end(&self) -> usize {
        self.gone + self.samples.len()
    }

    fn after(&self, from: usize) -> &[i16] {
        &self.samples[from.saturating_sub(self.gone).min(self.samples.len())..]
    }

    const fn has_voice(&self) -> bool {
        self.voice > 0 && self.end() >= WORD
    }

    /// Two minutes of a note, or without a word, or ten that nobody understood.
    const fn is_full(&self) -> bool {
        self.end() - if self.note { 0 } else { self.voice } >= MOST || self.samples.len() >= HELD
    }

    const fn turning(&self) -> Turning {
        match self.trouble {
            Some(trouble) => Turning::Broken(trouble),
            None if self.end() == 0 => Turning::Waits,
            None if self.is_full() => Turning::Full,
            None => Turning::Runs,
        }
    }
}

fn loud(samples: &[i16]) -> f32 {
    loudness(samples.iter().copied().map(level))
}

/// Where to cut these so that it goes through no word: in their second half.
fn half(samples: &[i16]) -> usize {
    samples.len() / 2 + quietest(&samples[samples.len() / 2..])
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
    use super::{LEAST, PART, RATE, Tape, Turning, WORD};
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
    fn a_note_ends_after_two_minutes_and_a_dictation_without_a_voice_or_its_microphone() {
        let full = |tape: &Tape, level| (0..300).position(|_| tape.put(Ok(piece(level))) == Turning::Full);
        let tape = Tape::new(true);
        assert_eq!((full(&tape, 0.1), tape.seconds()), (Some(240), 120));
        let tape = Tape::default();
        assert!(full(&tape, 0.1).is_none() && tape.seconds() > 148);
        assert!(full(&tape, 0.0).is_some_and(|nth| (239..=240).contains(&nth)), "nobody speaks for two minutes");
        let tape = Tape::default();
        let put = |_| tape.put(Ok(piece(0.1))) == Turning::Full;
        assert_eq!((0..1300).position(put), Some(1200), "nobody writes ten minutes down");
        let tape = Tape::default();
        tape.put(Ok(piece(0.1)));
        assert!(tape.put(Err(Trouble::Unplugged)) == Turning::Broken(Trouble::Unplugged));
        assert!(tape.whole(0).is_some());
    }

    #[test]
    fn a_long_one_is_heard_in_parts_and_let_go() {
        let tape = Tape::default();
        for _ in 0..210 {
            tape.put(Ok(piece(0.1)));
        }
        let second = RATE as usize;
        let to = |from, cuts: &[usize]| tape.part(from, PART, cuts.iter().copied()).map(|(_, to)| to);
        assert_eq!(to(0, &[40 * second, 99 * second, 104 * second]), Some(99 * second), "the last cut that fits");
        assert!(
            to(0, &[]).is_some_and(|to| (50 * second..100 * second).contains(&to)),
            "through the middle of no word"
        );
        assert_eq!(to(99 * second, &[99 * second, 104 * second]), None, "it is short enough");
        assert_eq!(tape.part(99 * second, 5 * second, [104 * second].into_iter()).unwrap().1, 104 * second);
        assert!(tape.part(99 * second, 5 * second, [].into_iter()).is_none(), "a word may be there");
        let before = (tape.end(), tape.piece(99 * second));
        tape.forget(99 * second);
        assert_eq!((tape.end(), tape.piece(99 * second)), before);
        assert!(tape.has_voice_after(100 * second) && !tape.rests_at(100 * second));
        tape.put(Ok(piece(0.0)));
        assert!(tape.rests_at(tape.end()));
    }
}
