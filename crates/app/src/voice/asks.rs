//! What a dictation asks of the core: to listen to the last seconds while a person speaks, then to all of it. A model
//! that writes while it hears gets each second once, and the rest at the end.

use super::{Dictation, Told};
use crate::{link::Link, store::News};
use api::{
    Empty, Method, RequestId,
    speech::{
        Cancel, CancelParams, ChunkParams, Heard, Read, StreamChunk, StreamFinish, StreamParams, StreamStart,
        Transcribe, TranscribeParams, Written,
    },
};

/// What the core listens to now.
pub(super) struct Asked {
    pub id: String,
    pub preview: bool,
    /// The last of a stream: when it fails, all of the recording is listened to instead.
    pub ends_stream: bool,
    pub of: Of,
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
    /// Begins to have it written while it is made, by a model that can.
    pub(super) fn stream(&mut self, link: &Link) {
        let Some(core) = self.core.as_ref().filter(|core| core.models.streaming) else { return };
        let (id, revision) = (name(), core.revision.clone());
        let of = id.clone();
        link.try_ask::<StreamStart>(StreamParams { request_id: id.clone(), revision }, |begun| {
            let nothing = |_| Heard { text: String::new(), language: None };
            News::Voice(Told::Words(of, begun.map(nothing).map_err(|problem| problem.message)))
        });
        self.asked = Some(Asked { id: id.clone(), preview: true, ends_stream: false, of: Of::Stream });
        self.stream = Some(Stream { id, next: 0, far: 0 });
    }

    /// Hands over a piece of it, or the last.
    fn tell<M: Method<Params = ChunkParams, Answer = Written>>(
        &mut self,
        link: &Link,
        Stream { id, next: sequence, .. }: Stream,
        audio: Option<String>,
        preview: bool,
    ) {
        let Some(core) = &self.core else { return };
        let params = ChunkParams { request_id: id.clone(), revision: core.revision.clone(), sequence, audio };
        let of = id.clone();
        link.try_ask::<M>(params, |written| {
            let heard = |Written { text }| Heard { text, language: None };
            News::Voice(Told::Words(of, written.map(heard).map_err(|problem| problem.message)))
        });
        self.asked = Some(Asked { id, preview, ends_stream: !preview, of: Of::Stream });
    }

    /// Has what was said since the last time listened to, if anything was.
    pub(super) fn preview(&mut self, link: &Link) -> bool {
        if self.asked.is_some() || self.quiet.is_some() {
            return false;
        }
        if let Some(stream) = &mut self.stream {
            let Some((audio, to)) = self.tape.piece(stream.far) else { return false };
            let piece = Stream { id: stream.id.clone(), ..*stream };
            (stream.next, stream.far) = (stream.next + 1, to);
            self.tell::<StreamChunk>(link, piece, Some(audio), true);
        } else {
            let (from, heard) = (self.understood.from, self.understood.heard);
            let Some((audio, to, cut)) = self.tape.said_since(from, heard, if self.pause() > 1.0 { 12 } else { 4 })
            else {
                return false;
            };
            self.ask(link, audio, true, Of::Tape { to, cut });
        }
        true
    }

    /// Has all of it listened to, or what is left of it.
    pub(super) fn whole(&mut self, link: &Link, audio: String) {
        match self.stream.take() {
            Some(stream) => {
                let rest = self.tape.rest(stream.far);
                self.tell::<StreamFinish>(link, stream, rest, false);
            }
            None => {
                // The words of a stream that failed are in the box already: the whole text goes on from those.
                let streams = self.core.as_ref().is_some_and(|core| core.models.streaming);
                let of = if streams { Of::Stream } else { Of::Tape { to: 0, cut: false } };
                self.ask(link, audio, false, of);
            }
        }
    }

    fn ask(&mut self, link: &Link, audio: String, preview: bool, of: Of) {
        let Some(core) = &self.core else { return };
        let id = name();
        let (revision, language) = (core.revision.clone(), self.language.clone());
        let app_language = Some(self.speaks.into());
        let params = TranscribeParams { request_id: id.clone(), revision, audio, preview, language, app_language };
        let name = id.clone();
        link.try_ask::<Transcribe>(params, |answer| {
            News::Voice(Told::Words(name, answer.map_err(|problem| problem.message)))
        });
        self.asked = Some(Asked { id, preview, ends_stream: false, of });
    }

    /// Has the core stop listening. It says so in its answer to what it was listening to.
    pub(super) fn cancel(&self, link: &Link) {
        let id = self.stream.as_ref().map(|stream| &stream.id).or(self.asked.as_ref().map(|asked| &asked.id));
        if let Some(id) = id {
            link.try_ask::<Cancel>(CancelParams { request_id: id.clone() }, |_| News::Done);
        }
    }
}
