//! Speaking to Boite: what a person says into their microphone is written where their caret is. The core turns the sound
//! into words, and nothing of it is left once they are there.

mod asks;
mod heard;
#[cfg_attr(target_arch = "wasm32", path = "browser/microphone.rs")]
mod microphone;
mod note;
mod pill;
mod sound;
mod spectrum;
mod tape;

pub use heard::{Piece, Trouble};
pub use microphone::{Microphone, names};
pub use note::{Ear, NOTE, length};
pub use pill::{Live, button};
pub use sound::loudness;

use crate::{
    app::Shown,
    composer::{Composer, field, put_caret},
    drafts::Written,
    link::Link,
    store::News,
    words::Words,
};
use api::{
    Empty,
    composer::Named,
    speech::{Heard, Status, Warm},
};
use asks::{Asked, Stream, greet};
use egui::{Context, text_edit::TextEditState};
use spectrum::Spectrum;
use tape::{Tape, Turning};

/// What a person does about it.
#[derive(Clone, Copy, Debug)]
pub enum Wish {
    Start,
    Finish,
    /// Has the same recording listened to once more.
    Again,
    Discard,
}

/// What the core says: how it listens, what it understood of a request, whether a model hears, or that it has a note.
pub enum Told {
    Core(Result<Box<Status>, String>),
    Words(String, Result<Heard, String>),
    Hears(note::Of, bool),
    Kept(String, Result<Named, String>),
}

/// Words that a person says instead of typing them.
pub struct Dictation {
    /// The box they are for: the person may be elsewhere when they come.
    of: Shown,
    /// It goes as it is, to a model that hears.
    note: bool,
    stage: Stage,
    tape: Tape,
    /// Open while the person speaks.
    microphone: Option<Microphone>,
    /// How the core listens, once it said so.
    core: Option<Box<Status>>,
    /// What the core listens to now: one thing at a time.
    asked: Option<Asked>,
    /// The model writes it down while it is made.
    stream: Option<Stream>,
    /// When what was said so far is listened to again.
    next: f64,
    /// Why it no longer is.
    quiet: Option<String>,
    /// The language of the window, for a model that cannot find out which one it hears.
    speaks: &'static str,
    /// What was understood so far, and its language: the next request has not to find it again.
    said: String,
    language: Option<String>,
    spectrum: Spectrum,
    /// The pass that drew it last.
    drawn: u64,
}

#[derive(PartialEq, Eq)]
enum Stage {
    /// The microphone has not given a sound yet, or the core has not answered.
    Opening,
    Speaking,
    /// The core listens to all of it, after what it was still listening to.
    Writing,
    Failed(Why),
}

#[derive(PartialEq, Eq)]
enum Why {
    Microphone(Trouble),
    /// The core has nothing to listen with.
    Setup,
    /// Nobody spoke.
    Silence,
    Core(String),
}

impl Dictation {
    fn begin(ctx: &Context, link: &Link, (of, note): (Shown, bool), (microphone, words): (&str, &Words)) -> Self {
        let tape = Tape::default();
        let (to, wake) = (tape.clone(), ctx.clone());
        let hear = move |heard| {
            let (before, now) = (to.turning(), to.put(heard));
            if now != before {
                wake.request_repaint();
            }
            matches!(now, Turning::Waits | Turning::Runs)
        };
        if !note {
            link.try_ask::<Warm>(Empty {}, |_| News::Done);
            greet(link);
        }
        Self {
            of,
            note,
            stage: Stage::Opening,
            tape,
            microphone: Some(Microphone::open(microphone, hear)),
            core: None,
            asked: None,
            stream: None,
            next: 0.0,
            quiet: None,
            speaks: words.code(),
            said: String::new(),
            language: None,
            spectrum: Spectrum::default(),
            drawn: ctx.cumulative_pass_nr(),
        }
    }

    /// Whether what is written has to wait for what is said.
    pub const fn is_busy(&self) -> bool {
        !matches!(self.stage, Stage::Failed(_))
    }

    pub fn is_of(&self, shown: Shown) -> bool {
        self.of == shown
    }

    /// The recording is there to be listened to again.
    fn keeps(&self) -> bool {
        matches!(self.stage, Stage::Failed(Why::Core(_) | Why::Silence)) && self.tape.has_voice()
    }

    /// Goes on from where the microphone and the core are. Says whether it is at another stage.
    fn tend(&mut self, now: f64, link: &Link) -> bool {
        match (&self.stage, self.tape.turning()) {
            (Stage::Opening | Stage::Speaking, Turning::Broken(trouble)) if !self.tape.has_voice() => {
                self.fail(Why::Microphone(trouble));
            }
            // What was said before the microphone went away is not lost.
            (Stage::Opening, Turning::Broken(_)) | (Stage::Speaking, Turning::Broken(_) | Turning::Full) => {
                self.finish(link);
            }
            (Stage::Opening, Turning::Runs | Turning::Full) if self.note || self.core.is_some() => {
                self.stage = Stage::Speaking;
                self.next = now + self.pause();
                self.stream(link);
            }
            (Stage::Speaking, _) if now >= self.next => {
                self.next = now + self.pause();
                self.preview(link);
                return false;
            }
            (Stage::Writing, _) if self.asked.is_none() && self.core.is_some() => {
                let Some(audio) = self.tape.whole() else {
                    self.cancel(link);
                    self.fail(Why::Silence);
                    return true;
                };
                self.whole(link, audio);
                return false;
            }
            _ => return false,
        }
        true
    }

    /// How long between two previews, in seconds.
    fn pause(&self) -> f64 {
        match &self.core {
            Some(core) if core.models.streaming => 0.4,
            Some(core) => f64::from(core.preview_interval_ms.max(1000)) / 1000.0,
            None => 2.5,
        }
    }

    fn finish(&mut self, link: &Link) {
        self.microphone = None;
        self.stage = Stage::Writing;
        // What a stream has heard so far is the beginning of the text.
        if self.stream.is_none() {
            self.cancel(link);
        }
    }

    /// Closes the microphone, and has what was said until then written down. Says whether there was something.
    fn rest(&mut self, link: &Link) -> bool {
        match self.stage {
            Stage::Opening | Stage::Speaking if self.tape.has_voice() => self.finish(link),
            Stage::Opening | Stage::Speaking => return false,
            Stage::Writing => {}
            Stage::Failed(_) => return self.keeps(),
        }
        true
    }

    fn fail(&mut self, why: Why) {
        self.microphone = None;
        self.stage = Stage::Failed(why);
    }

    /// Gives the words, once they are those of the whole recording.
    fn hear(&mut self, told: Told) -> Option<String> {
        match told {
            Told::Core(answer) if self.is_busy() && self.core.is_none() => match answer {
                Ok(core) if core.ready => self.core = Some(core),
                Ok(_) => self.fail(Why::Setup),
                Err(reason) => self.fail(Why::Core(reason)),
            },
            Told::Core(_) | Told::Hears(..) | Told::Kept(..) => {}
            Told::Words(id, answer) => {
                let asked = self.asked.take_if(|asked| asked.id == id)?;
                // The core is done with a stream that failed: the recording is still there as a whole.
                if answer.is_err() {
                    self.stream = None;
                }
                match answer {
                    Ok(heard) if asked.preview => {
                        self.language = heard.language.or(self.language.take());
                        if !heard.text.trim().is_empty() {
                            self.said = heard.text.trim().into();
                        }
                    }
                    Ok(heard) if heard.text.trim().is_empty() => self.fail(Why::Silence),
                    Ok(heard) => return Some(heard.text.trim().into()),
                    // The person was done, and this one was given up for it.
                    Err(_) if asked.preview && self.stage == Stage::Writing => {}
                    Err(reason) if asked.preview => self.quiet = Some(reason),
                    Err(reason) => self.fail(Why::Core(reason)),
                }
            }
        }
        None
    }
}

impl Composer {
    /// The dictation of this box.
    pub fn spoken(&self, shown: Shown) -> Option<&Dictation> {
        self.voice.as_ref().filter(|voice| voice.is_of(shown))
    }

    /// Whether a person sees the dictation: they may have another box before them, or a page over it.
    pub fn dictates(&self, ctx: &Context, shown: Shown) -> bool {
        self.spoken(shown).is_some_and(|voice| ctx.cumulative_pass_nr() <= voice.drawn + 1)
    }

    /// Does what a person asked of the dictation, with the microphone they chose and in the language of the window.
    pub fn speak(&mut self, ctx: &Context, link: &Link, by: (&str, &Words), (shown, wish): (Shown, Wish)) {
        match (wish, &mut self.voice) {
            (Wish::Start, _) => {
                match self.voice.take() {
                    Some(voice) if voice.of != shown && voice.keeps() => self.recordings.push(voice),
                    voice => voice.into_iter().for_each(|voice| voice.cancel(link)),
                }
                self.voice = Some(Dictation::begin(ctx, link, (shown, self.ear.hears() == Some(true)), by));
            }
            (Wish::Finish, Some(voice)) if voice.stage == Stage::Speaking => voice.finish(link),
            (Wish::Again, Some(voice)) if voice.keeps() => {
                voice.stage = Stage::Writing;
                if voice.core.is_none() && !voice.note {
                    greet(link);
                }
            }
            (Wish::Discard, _) => self.hush(link),
            _ => {}
        }
    }

    /// Lets go of the microphone and of what was said.
    pub fn hush(&mut self, link: &Link) {
        self.voice.take().into_iter().for_each(|voice| voice.cancel(link));
    }

    /// The person goes to another box: what they said is still written where they said it.
    pub fn part(&mut self, link: &Link, to: Option<Shown>) {
        if self.voice.as_mut().is_some_and(|voice| Some(voice.of) != to && !voice.rest(link)) {
            self.hush(link);
        }
    }

    /// Nobody is recorded who does not see it.
    pub fn cover(&mut self, link: &Link) {
        if self.voice.as_ref().is_some_and(|voice| voice.microphone.is_some()) {
            self.part(link, None);
        }
    }

    /// The box became that of the conversation which was just created: what is being said goes on there.
    pub fn follow(&mut self, from: Shown, to: Shown) {
        self.voice
            .iter_mut()
            .chain(&mut self.recordings)
            .filter(|voice| voice.of == from)
            .for_each(|voice| voice.of = to);
    }

    /// What the core says about the dictation. The words go where the caret is.
    pub fn listen(&mut self, ctx: &Context, shown: Shown, told: Told) {
        let Some(told) = self.noted(told) else { return };
        let Some(voice) = &mut self.voice else { return };
        if let Some(words) = voice.hear(told) {
            let (of, written) = (voice.of, self.drafts.of(voice.of));
            self.voice = None;
            if of == shown {
                write_down(ctx, written, &words);
            } else {
                let all = written.text.chars().count();
                written.text = placed(&written.text, all, all, &words).0;
                written.typed(ctx.input(|input| input.time));
            }
        }
    }

    /// Goes on with it after each frame.
    pub fn tend(&mut self, ctx: &Context, link: &Link, shown: Shown) {
        if shown.draft().is_some() {
            // The first project is there.
            self.follow(Shown::Nothing, shown);
        }
        if self.voice.as_ref().is_none_or(|voice| voice.of != shown && !voice.is_busy())
            && let Some(at) = self.recordings.iter().position(|voice| voice.of == shown)
        {
            let other = self.voice.replace(self.recordings.swap_remove(at));
            self.recordings.extend(other.filter(Dictation::keeps));
            ctx.request_repaint();
        }
        let hidden = ctx.input(|input| input.viewport().minimized == Some(true));
        if self.voice.as_ref().is_some_and(|voice| hidden || voice.drawn != ctx.cumulative_pass_nr()) {
            self.cover(link);
        }
        let Some(voice) = &mut self.voice else { return };
        if voice.tend(ctx.input(|input| input.time), link) || self.hand_over(link) {
            ctx.request_repaint();
        }
    }
}

/// Writes words where the caret is, in the place of what is selected.
fn write_down(ctx: &Context, written: &mut Written, words: &str) {
    let all = written.text.chars().count();
    let state = TextEditState::load(ctx, field()).and_then(|state| state.cursor.char_range());
    let [from, to] = state.map_or([all, all], |range| range.sorted_cursors().map(|end| end.index.0.min(all)));
    let (text, caret) = placed(&written.text, from, to, words);
    written.text = text;
    written.typed(ctx.input(|input| input.time));
    put_caret(ctx, caret);
    // The person may be writing somewhere else by now.
    let own = [field(), pill::dictate(), pill::mend()];
    ctx.memory_mut(|memory| {
        if memory.focused().is_none_or(|focused| own.contains(&focused)) {
            memory.request_focus(field());
        }
    });
}

/// The text with these words between two of its letters, a space on each side that needs one, and where they end.
fn placed(text: &str, from: usize, to: usize, words: &str) -> (String, usize) {
    let byte = |at: usize| text.char_indices().nth(at).map_or(text.len(), |(byte, _)| byte);
    let (before, after) = (&text[..byte(from)], &text[byte(to)..]);
    let left = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
    let right = if after.starts_with(char::is_alphanumeric) { " " } else { "" };
    ([before, left, words, right, after].concat(), from + left.len() + words.chars().count())
}

#[cfg(test)]
mod tests {
    use super::placed;

    #[test]
    fn words_go_between_others() {
        for (text, from, to, all, caret) in [
            ("", 0, 0, "deux mots", 9),
            ("Voilà", 5, 5, "Voilà deux mots", 15),
            ("Voilà ", 6, 6, "Voilà deux mots", 15),
            ("été, hiver", 3, 3, "été deux mots, hiver", 13),
            ("un trois", 3, 3, "un deux mots trois", 12),
            ("un seul mot", 3, 7, "un deux mots mot", 12),
        ] {
            assert_eq!(placed(text, from, to, "deux mots"), (all.into(), caret), "in {text:?}");
        }
    }
}
