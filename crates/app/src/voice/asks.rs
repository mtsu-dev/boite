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
        self.asked = Some(Asked { id: id.clone(), preview: true });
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
        self.asked = Some(Asked { id, preview });
    }

    /// Has what was said since the last time listened to.
    pub(super) fn preview(&mut self, link: &Link) {
        if self.asked.is_some() || self.quiet.is_some() {
            return;
        }
        if let Some(stream) = &mut self.stream {
            let Some((audio, to)) = self.tape.piece(stream.far) else { return };
            let piece = Stream { id: stream.id.clone(), ..*stream };
            (stream.next, stream.far) = (stream.next + 1, to);
            self.tell::<StreamChunk>(link, piece, Some(audio), true);
        } else if let Some(audio) = self.tape.lately(if self.pause() > 1.0 { 12 } else { 4 }) {
            self.ask(link, audio, true);
        }
    }

    /// Has all of it listened to, or what is left of it.
    pub(super) fn whole(&mut self, link: &Link, audio: String) {
        match self.stream.take() {
            Some(stream) => {
                let rest = self.tape.rest(stream.far);
                self.tell::<StreamFinish>(link, stream, rest, false);
            }
            None => self.ask(link, audio, false),
        }
    }

    fn ask(&mut self, link: &Link, audio: String, preview: bool) {
        let Some(core) = &self.core else { return };
        let id = name();
        let (revision, language) = (core.revision.clone(), self.language.clone());
        let app_language = Some(self.speaks.into());
        let params = TranscribeParams { request_id: id.clone(), revision, audio, preview, language, app_language };
        let of = id.clone();
        link.try_ask::<Transcribe>(params, |answer| {
            News::Voice(Told::Words(of, answer.map_err(|problem| problem.message)))
        });
        self.asked = Some(Asked { id, preview });
    }

    /// Has the core stop listening. It says so in its answer to what it was listening to.
    pub(super) fn cancel(&self, link: &Link) {
        let id = self.stream.as_ref().map(|stream| &stream.id).or(self.asked.as_ref().map(|asked| &asked.id));
        if let Some(id) = id {
            link.try_ask::<Cancel>(CancelParams { request_id: id.clone() }, |_| News::Done);
        }
    }
}
