//! Speaking to Boite: what a person says into their microphone is written where their caret is, while they say it. The core
//! turns the sound into words, and nothing of it is left once they are there.

mod asks;
mod heard;
#[cfg_attr(target_arch = "wasm32", path = "browser/microphone.rs")]
mod microphone;
mod note;
mod pill;
mod sound;
mod spectrum;
mod spoken;
mod tape;
mod understood;

pub use heard::{Piece, Trouble};
pub use microphone::{Microphone, names};
pub use note::{Ear, NOTE, length};
pub use pill::{Wrong, button};
pub use sound::loudness;

use crate::{
    app::Shown,
    composer::{Composer, field},
    link::Link,
    numbered,
    store::News,
    words::Words,
};
use api::{
    Empty,
    composer::Named,
    speech::{Engine, Heard, Status, Warm},
};
use asks::{Asked, Hearing, Of, Stream, greet};
use egui::Context;
use spectrum::Spectrum;
use spoken::Spoken;
use tape::{PART, PAUSED, Tape, Turning};
use understood::Understood;

/// How long a microphone that gives no sound keeps a screen lit, in seconds: nobody answers the question about it, or the
/// system took it without a word.
const MUTE: f64 = 60.0;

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
    /// How many samples it had given, and when the last of them came, or when it was asked for.
    heard: (usize, f64),
    /// How the core listens, once it said so, and whether it was asked that again.
    core: Option<Box<Status>>,
    greets: bool,
    /// What the core listens to now: one thing at a time.
    asked: Option<Asked>,
    /// The model writes it down while it is made.
    stream: Option<Stream>,
    /// When what was said so far is listened to again.
    next: f64,
    /// How many times in a row the core gave no words, and why once it was asked again in vain.
    misses: u32,
    quiet: Option<String>,
    /// What the box did not take when it came.
    owed: Option<(String, Of)>,
    /// The language of the window, for a model that cannot find out which one it hears.
    speaks: &'static str,
    /// What was understood so far, and its language: the next request has not to find it again.
    understood: Understood,
    language: Option<String>,
    /// Where that is in the text of the box.
    spoken: Spoken,
    spectrum: Spectrum,
    /// The pass that drew it last, and whether that was away from its box: what the person does there is not about it.
    drawn: u64,
    away: bool,
}

#[derive(PartialEq, Eq)]
enum Stage {
    /// The microphone has not given a sound yet, or the core has not answered.
    Opening,
    Speaking,
    /// The core listens to all of it, after what it was still listening to.
    Writing,
    /// Nothing is left to be written.
    Over,
    Failed(Why),
}

#[derive(PartialEq, Eq)]
enum Why {
    Microphone(Trouble),
    /// The core has nothing to listen with.
    Setup,
    /// Nobody spoke.
    Silence,
    /// A provider listens by now, and it was this machine when the person spoke: they decide whether it gets that.
    Left,
    Core(String),
}

impl Dictation {
    fn begin(
        ctx: &Context,
        link: &Link,
        (of, note, spoken): (Shown, bool, Spoken),
        (microphone, words): (&str, &Words),
    ) -> Self {
        let tape = Tape::new(note);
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
        let mut voice = Self::new(ctx, (of, note, spoken), tape, words.code());
        voice.microphone = Some(Microphone::open(microphone, hear));
        voice
    }

    fn new(ctx: &Context, (of, note, spoken): (Shown, bool, Spoken), tape: Tape, speaks: &'static str) -> Self {
        Self {
            of,
            note,
            stage: Stage::Opening,
            tape,
            microphone: None,
            heard: (0, ctx.input(|input| input.time)),
            core: None,
            greets: !note,
            asked: None,
            stream: None,
            next: 0.0,
            misses: 0,
            quiet: None,
            owed: None,
            speaks,
            understood: Understood::default(),
            language: None,
            spoken,
            spectrum: Spectrum::default(),
            drawn: ctx.cumulative_pass_nr(),
            away: false,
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
        matches!(self.stage, Stage::Failed(Why::Core(_) | Why::Silence | Why::Left)) && self.tape.has_voice()
    }

    /// Goes on from where the microphone and the core are. Says whether it is at another stage.
    fn tend(&mut self, now: f64, link: &Link) -> bool {
        let end = self.tape.end();
        if end != self.heard.0 {
            self.heard = (end, now);
        }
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
                // Somebody who says nothing for a moment waits for no words.
                let _ = self.part(link, PART) || self.preview(link) || self.part(link, PAUSED);
                return false;
            }
            (Stage::Writing, _) if self.asked.is_none() && self.core.is_some() && !self.greets => {
                let rest = self.understood.rest;
                if rest > 0 && !self.tape.has_voice_after(rest) {
                    self.cancel(link);
                    self.stage = Stage::Over;
                    return true;
                }
                let Some(audio) = self.tape.whole(rest) else {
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

    /// How long between two previews, in seconds: longer and longer while the core gives no words.
    fn pause(&self) -> f64 {
        let usual = match &self.core {
            Some(core) if core.models.streaming => 0.4,
            Some(core) => f64::from(core.preview_interval_ms.max(1000)) / 1000.0,
            None => 2.5,
        };
        if self.misses == 0 { usual } else { usual.max(f64::from(1_u32 << self.misses.min(3))) }
    }

    fn finish(&mut self, link: &Link) {
        self.microphone = None;
        self.stage = Stage::Writing;
        self.misses = 0;
        // What a stream has heard so far is the beginning of the text, and so is what has its last hearing.
        if self.stream.is_none() && self.asked.as_ref().is_some_and(|asked| asked.hearing == Hearing::First) {
            self.cancel(link);
        }
    }

    /// Closes the microphone, and has what was said until then written down. Says whether there was something.
    fn rest(&mut self, link: &Link) -> bool {
        match self.stage {
            Stage::Opening | Stage::Speaking if self.tape.has_voice() => self.finish(link),
            Stage::Opening | Stage::Speaking => return false,
            Stage::Writing | Stage::Over => {}
            Stage::Failed(_) => return self.keeps(),
        }
        true
    }

    fn fail(&mut self, why: Why) {
        self.microphone = None;
        self.stage = Stage::Failed(why);
    }

    /// Gives words to be written and what they are of, and whether they are the last.
    fn hear(&mut self, link: &Link, told: Told) -> Option<(String, Of, bool)> {
        self.greets &= !matches!(told, Told::Core(_));
        match told {
            Told::Core(answer) if self.is_busy() => match answer {
                Ok(core) if core.ready && self.core.as_ref().is_some_and(|had| leaves(had, &core)) => {
                    self.core = None;
                    self.fail(Why::Left);
                }
                Ok(core) if core.ready => self.core = Some(core),
                // It was ready before: it is asked again with what it is to hear.
                _ if self.core.is_some() => {}
                Ok(_) => self.fail(Why::Setup),
                Err(reason) => self.fail(Why::Core(reason)),
            },
            Told::Core(_) | Told::Hears(..) | Told::Kept(..) => {}
            Told::Words(id, answer) => {
                let asked = self.asked.take_if(|asked| asked.id == id)?;
                match answer {
                    Ok(heard) => return self.understand(link, &asked, heard),
                    Err(reason) => self.miss(link, &asked, reason),
                }
            }
        }
        None
    }

    fn understand(&mut self, link: &Link, asked: &Asked, heard: Heard) -> Option<(String, Of, bool)> {
        if !self.only_began() {
            (self.misses, self.quiet) = (0, None);
        }
        let text = heard.text.trim();
        let text = match asked.hearing {
            Hearing::First => {
                self.language = heard.language.or(self.language.take());
                if self.stage != Stage::Speaking {
                    return None;
                }
                let (text, goes_on) = match asked.of {
                    Of::Tape { to, cut } => (self.understood.so_far(text, to, cut), cut),
                    Of::Stream => (self.understood.last(text), self.is_behind()),
                };
                // The words after a cut come with these, so that none leaves the box in between.
                let waits = goes_on && self.preview(link) && matches!(asked.of, Of::Tape { .. });
                if waits { String::new() } else { text }
            }
            Hearing::Part(to) => self.understood.settles(text, to),
            Hearing::Last => {
                let text = self.understood.last(text);
                if !text.is_empty() {
                    return Some((text, asked.of, true));
                }
                if self.understood.rest == 0 || self.understood.is_nothing() {
                    self.fail(Why::Silence);
                } else {
                    self.stage = Stage::Over;
                }
                text
            }
        };
        (!text.is_empty()).then_some((text, asked.of, false))
    }

    /// The core gave no words of this. All that was said is still there, and it is asked again: it starts a model that
    /// ended once more, and its settings may have changed.
    fn miss(&mut self, link: &Link, asked: &Asked, reason: String) {
        self.stream = None;
        if !self.is_busy() {
            // It ended meanwhile and says why, such as a provider that would get the recording: this is no other reason.
            return;
        }
        let was_given_up = asked.hearing == Hearing::First && self.stage == Stage::Writing;
        if was_given_up || asked.ends_stream && asked.hearing == Hearing::Last {
            return;
        }
        self.misses += 1;
        self.greets = true;
        greet(link);
        match self.stage {
            _ if self.misses < 2 => {}
            Stage::Speaking => self.quiet = Some(reason),
            _ => self.fail(Why::Core(reason)),
        }
    }
}

/// Whether what was said on this machine would go to a provider.
fn leaves(had: &Status, now: &Status) -> bool {
    had.engine == Engine::Local && now.engine != Engine::Local
}

impl Composer {
    /// The dictation of this box.
    pub fn spoken(&self, shown: Shown) -> Option<&Dictation> {
        self.voice.as_ref().filter(|voice| voice.is_of(shown))
    }

    /// Whether a person sees the dictation: they may have another box before them, or a page over it.
    pub fn dictates(&self, ctx: &Context, shown: Shown) -> bool {
        self.spoken(shown).is_some_and(|voice| !voice.away && ctx.cumulative_pass_nr() <= voice.drawn + 1)
    }

    /// Does what a person asked of the dictation, with the microphone they chose and in the language of the window.
    pub fn speak(&mut self, ctx: &Context, link: &Link, by: (&str, &Words), (shown, wish): (Shown, Wish)) {
        match (wish, &mut self.voice) {
            (Wish::Start, _) => {
                match self.voice.take() {
                    Some(voice) if voice.of != shown && voice.keeps() => self.recordings.push(voice),
                    voice => voice.into_iter().for_each(|voice| voice.cancel(link)),
                }
                let mut at = self.selected(ctx, shown);
                let written = self.drafts.of(shown);
                // The name of a picture stands for its file: the words come after it.
                if !numbered::tokens(&written.text[at.clone()], written.pictures()).is_empty() {
                    at.start = at.end;
                    self.puts(ctx, shown, at.end);
                }
                let spoken = Spoken::new(&self.drafts.of(shown).text, at);
                let of = (shown, self.ear.hears() == Some(true), spoken);
                self.voice = Some(Dictation::begin(ctx, link, of, by));
            }
            (Wish::Finish, Some(voice)) if voice.stage == Stage::Speaking => voice.finish(link),
            (Wish::Again, Some(voice)) if voice.keeps() => {
                (voice.stage, voice.misses) = (Stage::Writing, 0);
                if voice.core.is_none() && !voice.note {
                    voice.greets = true;
                    greet(link);
                }
            }
            (Wish::Discard, _) => self.discard(ctx, link),
            _ => {}
        }
    }

    /// The person wants none of it: the box is as it was before.
    fn discard(&mut self, ctx: &Context, link: &Link) {
        let Some(mut voice) = self.voice.take() else { return };
        voice.cancel(link);
        let selected = self.selected(ctx, voice.of);
        let before = self.drafts.of(voice.of).text.clone();
        let mut text = before.clone();
        if let Some(selected) = voice.spoken.discard(&mut text, selected) {
            self.rewrites(ctx, voice.of, (text, selected), &before);
        }
    }

    /// Lets go of the microphone and of what was said. The words that are written stay.
    pub fn hush(&mut self, link: &Link) {
        self.voice.take().into_iter().for_each(|voice| voice.cancel(link));
    }

    /// What is being said ends here, and is still written where it was said.
    pub fn part(&mut self, link: &Link) {
        if self.voice.as_mut().is_some_and(|voice| !voice.rest(link)) {
            self.hush(link);
        }
    }

    /// Nobody is recorded who does not see it.
    pub fn cover(&mut self, link: &Link) {
        if self.voice.as_ref().is_some_and(Dictation::is_open) {
            self.part(link);
        }
    }

    /// Nothing is left of what was said in this box.
    pub fn forget(&mut self, link: &Link, of: Shown) {
        self.recordings.retain(|voice| voice.of != of);
        if self.spoken(of).is_some() {
            self.hush(link);
        }
    }

    /// What is in the box goes to another one, as when its conversation was just created: what is being said goes on there.
    pub fn follow(&mut self, from: Shown, to: Shown) {
        self.voice
            .iter_mut()
            .chain(&mut self.recordings)
            .filter(|voice| voice.of == from)
            .for_each(|voice| voice.of = to);
    }

    /// What the core says about the dictation. Its words go in the box they were said for.
    pub fn listen(&mut self, ctx: &Context, link: &Link, told: Told) {
        let Some(told) = self.noted(told) else { return };
        let Some(mut voice) = self.voice.take() else { return };
        let words = voice.hear(link, told);
        if words.is_some_and(|words| self.write_down(ctx, &mut voice, words)) {
            self.ends(ctx, &voice);
        } else {
            self.voice = Some(voice);
        }
    }

    /// Writes what was understood in the place of what was before. Says whether that was the last of it.
    fn write_down(&mut self, ctx: &Context, voice: &mut Dictation, (text, of, is_last): (String, Of, bool)) -> bool {
        let Dictation { of: shown, spoken, understood, tape, owed, .. } = voice;
        *owed = None;
        if self.composing && !is_last && self.is_here(*shown) {
            // The letter that the person is choosing would be lost.
            *owed = Some((text, of));
            return false;
        }
        let is_written = understood.write(of, &text, |words, joined| {
            let had = self.selected(ctx, *shown);
            let mut text = self.drafts.of(*shown).text.clone();
            let Some(selected) = spoken.write(&mut text, had.clone(), (words, joined)) else { return false };
            if text != self.drafts.of(*shown).text || selected != had {
                self.rewrites(ctx, *shown, (text, selected), spoken.before());
            }
            true
        });
        tape.forget(understood.rest);
        is_last && (is_written || !tape.has_voice_after(understood.rest))
    }

    /// Writes what the box did not take when it came, once the person has chosen their letter or nothing else comes.
    fn catch_up(&mut self, ctx: &Context) {
        let is_free = !self.composing;
        let due = self.voice.take_if(|voice| voice.owed.is_some() && (is_free || voice.stage == Stage::Over));
        let Some(mut voice) = due else { return };
        let is_over = voice.stage == Stage::Over;
        let owed = voice.owed.take();
        let is_done = owed.is_none_or(|(text, of)| self.write_down(ctx, &mut voice, (text, of, is_over)));
        if is_over && !is_done {
            // The words before are the person's by now: there is more to hear.
            voice.stage = Stage::Writing;
        }
        self.voice = Some(voice);
    }

    /// The person goes on with the keyboard, unless they are writing somewhere else by now.
    fn ends(&self, ctx: &Context, voice: &Dictation) {
        let own = [field(), pill::dictate(), pill::mend()];
        ctx.memory_mut(|memory| {
            if !voice.away && self.is_here(voice.of) && memory.focused().is_none_or(|focused| own.contains(&focused)) {
                memory.request_focus(field());
            }
        });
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
        self.catch_up(ctx);
        if let Some(voice) = self.voice.take_if(|voice| voice.stage == Stage::Over) {
            self.ends(ctx, &voice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::Desk;
    use api::speech::{KeyState, Models};

    fn listens(engine: Engine) -> Box<Status> {
        Box::new(Status {
            revision: String::new(),
            engine,
            ready: true,
            local_ready: true,
            groq_key_set: true,
            openrouter_key_set: false,
            groq_key_state: KeyState::Working,
            openrouter_key_state: KeyState::Working,
            error: None,
            preview_interval_ms: 1500,
            models: Models::default(),
        })
    }

    #[test]
    fn a_refusal_that_comes_late_does_not_hide_that_a_provider_listens_now() {
        let folder = std::env::temp_dir().join(format!("boite-said-late-{}", std::process::id()));
        let link = Link::new(&Desk::plain(folder.clone()), || {}).unwrap();
        let box_of = (Shown::Nothing, false, Spoken::new("", 0..0));
        let mut voice = Dictation::new(&Context::default(), box_of, Tape::new(false), "en");
        (voice.stage, voice.core) = (Stage::Speaking, Some(listens(Engine::Local)));
        let asks = |voice: &mut Dictation, id: &str| {
            let of = Of::Tape { to: 0, cut: false };
            voice.asked = Some(Asked { id: id.into(), hearing: Hearing::First, ends_stream: false, of });
        };
        let refused = |id: &str| Told::Words(id.into(), Err("The Voice settings changed.".into()));
        asks(&mut voice, "one");
        voice.hear(&link, refused("one"));
        // The next one is on its way before the core has said how it listens now.
        asks(&mut voice, "two");
        voice.hear(&link, Told::Core(Ok(listens(Engine::Api))));
        assert!(voice.stage == Stage::Failed(Why::Left));
        voice.hear(&link, refused("two"));
        assert!(voice.stage == Stage::Failed(Why::Left));
        drop(link);
        let _ = std::fs::remove_dir_all(folder);
    }
}
