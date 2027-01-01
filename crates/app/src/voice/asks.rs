//! What a dictation asks of the core: to listen to the last seconds while a person speaks, then to all of it. A model
//! that writes while it hears gets each second once, and the rest at the end. The core takes two minutes at once: the
//! beginning of a longer one has its last hearing while the person goes on.

use super::{
    Dictation, Told,
    tape::{PART, PIECE},
};
use crate::{link::Link, store::News};
use api::{
    Empty, Method, RequestId,
    speech::{
        Cancel, CancelParams, ChunkParams, Heard, Read, StreamChunk, StreamFinish, StreamParams, StreamStart,
        Transcribe, TranscribeParams, Written,
    },
};

/// From how long on a stream ends at the next pause, and another begins.
const LONG: usize = PART * 4 / 5;

/// What the core listens to now.
pub(super) struct Asked {
    pub id: String,
    pub hearing: Hearing,
    /// The last of a stream: when it fails, its recording is listened to instead.
    pub ends_stream: bool,
    pub of: Of,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Hearing {
    /// The words can still change.
    First,
    /// The last one of what comes before this sample.
    Part(usize),
    /// That of all that is left.
    Last,
}

/// What it gives the words of.
#[derive(Clone, Copy)]
pub(super) enum Of {
    /// A piece of the recording up to this sample, with more behind when it was cut there.
    Tape { to: usize, cut: bool },
    /// All that went to it so far.
    Stream,
}

/// A recording that goes to the core in pieces.
pub(super) struct Stream {
    id: String,
    /// The number of the next piece, and the samples before it.
    next: i64,
    far: usize,
}

/// The name of a request: the core takes letters, digits and hyphens.
pub(super) fn name() -> String {
    RequestId::new().to_string().replace('_', "-")
}

/// Asks the core how it listens.
pub(super) fn greet(link: &Link) {
    link.try_ask::<Read>(Empty {}, |answer| {
        News::Voice(Told::Core(answer.map(Box::new).map_err(|problem| problem.message)))
    });
}

impl Dictation {
    /// Whether a model writes it while it is made.
    fn streams(&self) -> bool {
        self.core.as_ref().is_some_and(|core| core.models.streaming)
    }

    /// Begins to have what is left of it written while it is made, by a model that can. Says whether there is one.
    pub(super) fn stream(&mut self, link: &Link) -> bool {
        let Some(core) = self.core.as_ref().filter(|core| core.models.streaming) else { return false };
        let (id, revision) = (name(), core.revision.clone());
        let of = id.clone();
        link.try_ask::<StreamStart>(StreamParams { request_id: id.clone(), revision }, |begun| {
            let nothing = |_| Heard { text: String::new(), language: None };
            News::Voice(Told::Words(of, begun.map(nothing).map_err(|problem| problem.message)))
        });
        self.asked = Some(Asked { id: id.clone(), hearing: Hearing::First, ends_stream: false, of: Of::Stream });
        self.stream = Some(Stream { id, next: 0, far: self.understood.rest });
        true
    }

    /// Hands over a piece of it, or the last.
    fn tell<M: Method<Params = ChunkParams, Answer = Written>>(
        &mut self,
        link: &Link,
        Stream { id, next: sequence, .. }: Stream,
        audio: Option<String>,
        hearing: Hearing,
    ) {
        let Some(core) = &self.core else { return };
        let params = ChunkParams { request_id: id.clone(), revision: core.revision.clone(), sequence, audio };
        let of = id.clone();
        link.try_ask::<M>(params, |written| {
            let heard = |Written { text }| Heard { text, language: None };
            News::Voice(Told::Words(of, written.map(heard).map_err(|problem| problem.message)))
        });
        self.asked = Some(Asked { id, hearing, ends_stream: hearing != Hearing::First, of: Of::Stream });
    }

    /// Has what was said since the last time listened to, if anything was.
    pub(super) fn preview(&mut self, link: &Link) -> bool {
        if self.asked.is_some() {
            return false;
        }
        if let Some(mut stream) = self.stream.take() {
            let long = stream.far - self.understood.rest;
            if long >= PART || long >= LONG && self.tape.rests_at(stream.far) {
                let to = Hearing::Part(stream.far);
                self.tell::<StreamFinish>(link, stream, None, to);
                return true;
            }
            let piece = Stream { id: stream.id.clone(), ..stream };
            let heard = self.tape.piece(stream.far);
            if let Some((_, to)) = heard {
                (stream.next, stream.far) = (stream.next + 1, to);
            }
            self.stream = Some(stream);
            let Some((audio, _)) = heard else { return false };
            self.tell::<StreamChunk>(link, piece, Some(audio), Hearing::First);
        } else if self.streams() {
            return self.stream(link);
        } else {
            let (from, heard) = (self.understood.from, self.understood.heard);
            let Some((audio, to, cut)) = self.tape.said_since(from, heard, if self.pause() > 1.0 { 12 } else { 4 })
            else {
                return false;
            };
            self.ask(link, audio, Hearing::First, Of::Tape { to, cut });
        }
        true
    }

    /// Whether all that the core answered so far is that a stream began: nothing of its words yet.
    pub(super) fn only_began(&self) -> bool {
        self.stream.as_ref().is_some_and(|stream| stream.next == 0)
    }

    /// Whether more was said to a stream than it has got so far.
    pub(super) fn is_behind(&self) -> bool {
        self.stream.as_ref().is_some_and(|stream| self.tape.end() > stream.far + PIECE)
    }

    /// Has a first part of what is left listened to for the last time, once there is this much of it.
    pub(super) fn part(&mut self, link: &Link, least: usize) -> bool {
        let rest = self.understood.rest;
        if self.asked.is_some() || self.stream.is_some() || !self.tape.has_voice_after(rest) {
            return false;
        }
        let Some((audio, to)) = self.tape.part(rest, least, self.understood.cuts()) else { return false };
        self.ask(link, audio, Hearing::Part(to), self.of());
        true
    }

    /// Has all that is left listened to, or the next part of it while it is too long.
    pub(super) fn whole(&mut self, link: &Link, audio: String) {
        let is_long = self.tape.end() - self.understood.rest > PART;
        if is_long && (self.stream.is_some() && self.preview(link) || self.part(link, PART)) {
            return;
        }
        if let Some(stream) = self.stream.take() {
            let rest = self.tape.rest(stream.far);
            self.tell::<StreamFinish>(link, stream, rest, Hearing::Last);
        } else {
            self.ask(link, audio, Hearing::Last, self.of());
        }
    }

    /// The words of a stream that failed are in the box already: the whole text goes on from those.
    fn of(&self) -> Of {
        if self.streams() { Of::Stream } else { Of::Tape { to: 0, cut: false } }
    }

    fn ask(&mut self, link: &Link, audio: String, hearing: Hearing, of: Of) {
        let Some(core) = &self.core else { return };
        let id = name();
        let (revision, language) = (core.revision.clone(), self.language.clone());
        let app_language = Some(self.speaks.into());
        let preview = hearing == Hearing::First;
        let params = TranscribeParams { request_id: id.clone(), revision, audio, preview, language, app_language };
        let name = id.clone();
        link.try_ask::<Transcribe>(params, |answer| {
            News::Voice(Told::Words(name, answer.map_err(|problem| problem.message)))
        });
        self.asked = Some(Asked { id, hearing, ends_stream: false, of });
    }

    /// Has the core stop listening. It says so in its answer to what it was listening to.
    pub(super) fn cancel(&self, link: &Link) {
        let id = self.stream.as_ref().map(|stream| &stream.id).or(self.asked.as_ref().map(|asked| &asked.id));
        if let Some(id) = id {
            link.try_ask::<Cancel>(CancelParams { request_id: id.clone() }, |_| News::Done);
        }
    }
}
