//! What listens to a dictation: `boite speech`, a process that holds a model of up to four gigabytes, so that the core
//! never does. It hears with a library that comes with its models, or by itself with [`tiny`]. It ends with its input,
//! and leaves nothing behind.
//!
//! The core [asks](Ask) in frames, each with the sound it is about, and hears one line of JSON for each, an [`Answer`].
//! What it asked and does not want any more gets none.

mod tiny;

pub use crate::os::sherpa::LIBRARY;

use crate::{
    frame,
    os::sherpa::{RATE, Recognizer, Stream},
};
use anyhow::{Result, bail};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::{
    io::{Write, stdout},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Sender, channel},
    },
    thread,
};
use tiny::Tiny;
use tokio::{io::stdin, runtime::Builder};

/// The longest piece a model hears at once: past half a minute Cohere leaves most of it out and Parakeet hears worse.
const LONGEST: usize = 28 * RATE;
/// Before this a piece is not cut, however quiet it is.
const SHORTEST: usize = 18 * RATE;
/// A pause is looked for in steps of this.
const PAUSE: usize = RATE / 10;

/// How a model listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    /// Parakeet: a whole recording at once, in the language it finds.
    Parakeet,
    /// Cohere: a whole recording at once, in the language it is told.
    Cohere,
    /// Nemotron: as the sound arrives.
    Nemotron,
    /// TinyASR: a whole recording at once, in the language it is told or finds, without a library.
    Tinyasr,
}

/// Each has a number, higher than the one before.
#[derive(Debug, Serialize, Deserialize)]
pub struct Ask {
    pub id: u64,
    pub what: What,
}

/// A language is two letters, or nothing.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    /// The text of a whole recording.
    Hear { language: String },
    /// A recording that is still being made. There is one at a time.
    Begin { language: String },
    /// More of it: the text so far.
    More,
    /// The last of it: the whole text.
    End,
    /// Nothing asked so far is wanted any more, this number included.
    Stop,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Answer {
    /// The model is there.
    Ready,
    Heard {
        id: u64,
        text: String,
    },
    /// The engine did not do it.
    Failed {
        id: u64,
    },
}

impl Voice {
    pub fn name(self) -> &'static str {
        match self {
            Self::Parakeet => "parakeet",
            Self::Cohere => "cohere",
            Self::Nemotron => "nemotron",
            Self::Tinyasr => "tinyasr",
        }
    }
}

/// What the core writes to ask for something, with its sound: samples of 16 bits, 16 kHz, one voice.
pub async fn frame(ask: &Ask, sound: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(sound.len() + 80);
    frame::write(&mut bytes, ask, sound).await?;
    Ok(bytes)
}

/// The process itself, until its input ends.
pub fn run(library: &str, model: &str, voice: &str, threads: &str) -> Result<()> {
    let voices = [Voice::Parakeet, Voice::Cohere, Voice::Nemotron, Voice::Tinyasr];
    let Some(voice) = voices.into_iter().find(|one| one.name() == voice) else { bail!("no voice is called {voice}") };
    let (library, model) = (Path::new(library), Path::new(model));
    let engine = match voice {
        Voice::Tinyasr => Engine::Tiny(Tiny::load(model, threads.parse()?)?.into()),
        _ => Engine::Library(Recognizer::load(library, model, voice, threads.parse()?)?),
    };
    let (asks, asked) = channel();
    let unwanted = Arc::new(AtomicU64::new(0));
    let stopped = unwanted.clone();
    thread::spawn(move || listen(&asks, &stopped));
    say(&Answer::Ready)?;
    let mut ear = Ear { engine: &engine, voice, stream: None, unwanted: &unwanted };
    for (Ask { id, what }, sound) in asked {
        match ear.answer(id, what, &sound) {
            Ok(Some(text)) => say(&Answer::Heard { id, text })?,
            Ok(None) => {}
            // What the library says may hold what somebody dictated.
            Err(_) => say(&Answer::Failed { id })?,
        }
    }
    Ok(())
}

/// Takes what the core asks while the engine works, so that it learns of what is not wanted any more.
fn listen(asks: &Sender<(Ask, Bytes)>, unwanted: &AtomicU64) {
    let Ok(runtime) = Builder::new_current_thread().build() else { return };
    runtime.block_on(async {
        let mut from = stdin();
        while let Ok(Some((ask, sound))) = frame::read::<Ask>(&mut from).await {
            if ask.what == What::Stop {
                unwanted.fetch_max(ask.id, Relaxed);
            }
            if asks.send((ask, sound)).is_err() {
                return;
            }
        }
    });
}

fn say(answer: &Answer) -> Result<()> {
    let mut out = stdout().lock();
    writeln!(out, "{}", serde_json::to_string(answer)?)?;
    Ok(out.flush()?)
}

enum Engine {
    Library(Recognizer),
    Tiny(Box<Tiny>),
}

struct Ear<'a> {
    engine: &'a Engine,
    voice: Voice,
    stream: Option<Stream<'a>>,
    unwanted: &'a AtomicU64,
}

impl Ear<'_> {
    /// The text there is to answer, or `None` when nobody wants one.
    fn answer(&mut self, id: u64, what: What, sound: &[u8]) -> Result<Option<String>> {
        let samples: Vec<_> =
            sound.as_chunks().0.iter().map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.).collect();
        match what {
            What::Stop => self.stream = None,
            _ if self.is_unwanted(id) => {}
            What::Hear { language } if self.voice == Voice::Nemotron => {
                self.stream = Some(self.engine.stream(&language)?);
                return self.follow(id, &samples, true);
            }
            What::Hear { language } => return self.whole(id, &samples, &language),
            What::Begin { language } => {
                self.stream = Some(self.engine.stream(&language)?);
                return Ok(Some(String::new()));
            }
            What::More => return self.follow(id, &samples, false),
            What::End => return self.follow(id, &samples, true),
        }
        Ok(None)
    }

    fn is_unwanted(&self, id: u64) -> bool {
        id <= self.unwanted.load(Relaxed)
    }

    fn whole(&self, id: u64, samples: &[f32], language: &str) -> Result<Option<String>> {
        if let Engine::Tiny(tiny) = self.engine {
            return tiny.hear(samples, language, || self.is_unwanted(id));
        }
        let mut texts = vec![];
        for piece in pieces(samples) {
            if self.is_unwanted(id) {
                return Ok(None);
            }
            let stream = self.engine.stream(language)?;
            if self.voice == Voice::Cohere {
                // The library lets it write six tokens for a second of sound, silence included, and stops it there.
                // Fast French passes that: 13.2 % of its words were wrong, and 6.4 % with half as much silence after it.
                stream.hear(&[piece, &vec![0.; piece.len() / 2]].concat());
            } else {
                stream.hear(piece);
            }
            stream.step();
            texts.push(stream.text().trim().to_string());
        }
        texts.retain(|text| !text.is_empty());
        Ok(Some(texts.join(" ")))
    }

    fn follow(&mut self, id: u64, samples: &[f32], is_last: bool) -> Result<Option<String>> {
        let Some(stream) = &self.stream else { bail!("nobody began") };
        if !samples.is_empty() {
            stream.hear(samples);
        }
        if is_last {
            // It is a moment behind what it hears, and catches up in silence.
            stream.hear(&[0.; RATE]);
            stream.finish();
        }
        while !self.is_unwanted(id) && stream.step() {}
        let text = stream.text();
        if is_last {
            self.stream = None;
        }
        Ok((!self.is_unwanted(id)).then_some(text))
    }
}

impl Engine {
    fn stream(&self, language: &str) -> Result<Stream<'_>> {
        match self {
            Self::Library(recognizer) => recognizer.stream(language),
            Self::Tiny(_) => bail!("it hears a recording that is whole"),
        }
    }
}

/// A recording in pieces that a model can hear at once, each cut in the middle of the quietest moment of its last ten
/// seconds, so that no word is in two of them.
fn pieces(mut samples: &[f32]) -> Vec<&[f32]> {
    let mut pieces = vec![];
    while samples.len() > LONGEST {
        let loudness = |moment: &[f32; PAUSE]| moment.iter().map(|sample| sample * sample).sum::<f32>();
        let moments = samples[SHORTEST..LONGEST].as_chunks().0.iter().map(loudness).enumerate();
        let quietest = moments.min_by(|(_, a), (_, b)| a.total_cmp(b)).map_or(0, |(at, _)| at);
        let (piece, rest) = samples.split_at(SHORTEST + quietest * PAUSE + PAUSE / 2);
        pieces.push(piece);
        samples = rest;
    }
    pieces.push(samples);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_recording_is_cut_where_nobody_speaks() {
        let mut samples = vec![0.5; 70 * RATE];
        for pause in [22, 47] {
            samples[pause * RATE..][..PAUSE].fill(0.);
        }
        let lengths: Vec<_> = pieces(&samples).iter().map(|piece| piece.len()).collect();
        assert_eq!(lengths, [22 * RATE + PAUSE / 2, 25 * RATE - PAUSE / 2, 23 * RATE]);
        assert_eq!(pieces(&samples[..LONGEST]).len(), 1);
    }
}
