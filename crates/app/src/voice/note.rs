//! Raw audio: a model that hears gets what a person says as they said it, in a file of the message. Nothing of it is
//! written down, and it is here until the core has it.

use super::{Dictation, Stage, Told, Why, asks};
use crate::{
    app::Shown,
    choices,
    composer::Composer,
    experiments::Experiment,
    files::File,
    kept::Kept,
    link::Link,
    store::{News, Store},
    texts::Text,
};
use api::{
    AccountId, Time,
    attachments::{Hears, HearsParams},
    composer::{Asset, AssetPut, AssetPutParams, Named},
    messages::{Attachment, Kind},
};

pub const NOTE: Text = Text("Voice note", "Note vocale");

/// What a box writes to: the agent, the account, the model, and how many media that one is said to take.
pub type Of = (String, AccountId, String, usize);

/// Whether what a box writes to hears.
#[derive(Default)]
pub struct Ear {
    of: Option<Of>,
    hears: Option<bool>,
}

impl Ear {
    /// Nothing while the core has not said it.
    pub fn hears(&self) -> Option<bool> {
        if self.of.is_some() { self.hears } else { Some(false) }
    }

    /// Turns to what a box writes to. Gives it back when the core is to be asked.
    fn turn(&mut self, of: Option<Of>) -> Option<Of> {
        if self.of == of {
            return None;
        }
        // The list of the models only tells more of the same one: the button does not go while a person presses it.
        let same = |of: &Of| (of.0.clone(), of.1, of.2.clone());
        if self.of.as_ref().map(same) != of.as_ref().map(same) {
            self.hears = None;
        }
        self.of = of.clone();
        of
    }
}

/// How long a note is, in seconds, as the name of its file says before its sound is there.
pub fn length(name: &str) -> Option<f64> {
    let (at, lasts) = name.strip_prefix("voice-note-")?.rsplit_once('.')?.0.split_once('-')?;
    at.parse::<u64>().ok()?;
    Some(lasts.parse::<u32>().ok()? as f64 / 1000.0)
}

impl Composer {
    /// Asks whether the model of this box hears, once for each.
    pub fn attend(&mut self, link: &Link, store: &Store, kept: &Kept, shown: Shown) {
        let is_raw = kept.voice.enabled && kept.voice.raw && kept.experiments.is_on(Experiment::RawAudio);
        let choice = || match shown {
            Shown::Thread(id) => store.thread(id).map(choices::of),
            Shown::Settings(_) => None,
            _ => self.drafts.get(shown).and_then(|written| written.choice.clone()).or_else(|| choices::first(store)),
        };
        let of = (is_raw && store.connected).then(choice).flatten().and_then(|choice| {
            let media = choices::model(store, &choice).map_or(0, |model| model.media.len());
            Some((choice.provider_id, choice.account_id, choice.model?, media))
        });
        let Some(of) = self.ear.turn(of) else { return };
        let (provider_id, account_id, model, _) = of.clone();
        link.try_ask::<Hears>(HearsParams { provider_id, account_id, model: Some(model) }, move |answer| {
            News::Voice(Told::Hears(of, answer.is_ok_and(|heard| heard.audio.iter().any(|sound| sound == "wav"))))
        });
    }

    /// Has the core keep a note, once the microphone is closed. Says whether there is nothing to keep.
    pub(super) fn hand_over(&mut self, link: &Link) -> bool {
        let is_due = |voice: &&mut Dictation| voice.note && voice.stage == Stage::Writing && voice.asked.is_none();
        let Some(voice) = self.voice.as_mut().filter(is_due) else { return false };
        let Some(data) = voice.tape.whole(0) else {
            voice.fail(Why::Silence);
            return true;
        };
        let id = voice.asks();
        let name = Some(format!("voice-note-{}-{}.wav", Time::now().0, voice.tape.lasts()));
        let (kind, mime_type) = (Kind::File, "audio/wav".to_string());
        let attachment = Attachment { kind, mime_type: mime_type.clone(), data, name: name.clone() };
        let incognito = self.drafts.of(voice.of).private;
        link.try_ask::<AssetPut>(AssetPutParams { attachment, incognito }, move |answer| {
            let named = answer.map(|Asset { asset_id }| Named { kind, mime_type, name, asset_id });
            News::Voice(Told::Kept(id, named.map_err(|problem| problem.message)))
        });
        false
    }

    /// What the core says of a note. Gives back what is of something else.
    pub(super) fn noted(&mut self, told: Told) -> Option<Told> {
        match told {
            Told::Hears(of, hears) if self.ear.of.as_ref() == Some(&of) => self.ear.hears = Some(hears),
            Told::Hears(..) => {}
            Told::Kept(id, named) => {
                let mut voice = self.voice.take_if(|voice| voice.asked.as_ref().is_some_and(|asked| asked.id == id))?;
                voice.asked = None;
                match named {
                    Ok(named) => {
                        let written = self.drafts.of(voice.of);
                        written.files.push(File::note(named, voice.tape.whole(0).unwrap_or_default()));
                        written.typed(0.0);
                    }
                    Err(why) => {
                        voice.fail(Why::Core(why));
                        self.voice = Some(voice);
                    }
                }
            }
            told => return Some(told),
        }
        None
    }
}

impl Dictation {
    fn asks(&mut self) -> String {
        let id = asks::name();
        self.asked = Some(asks::Asked {
            id: id.clone(),
            hearing: asks::Hearing::Last,
            ends_stream: false,
            of: asks::Of::Stream,
        });
        id
    }
}

#[cfg(test)]
mod tests {
    use super::{AccountId, Ear, length};

    #[test]
    fn a_note_says_how_long_it_is() {
        assert_eq!(length("voice-note-123-4800.webm"), Some(4.8));
        for other in ["voice-note-123.wav", "voice-note-a-4800.wav", "song.wav", "voice-note-123-4800", ""] {
            assert_eq!(length(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_button_stays_while_the_list_of_models_comes() {
        let account = AccountId::new();
        let of = |model: &str, media| Some(("codex".to_string(), account, model.to_string(), media));
        let mut ear = Ear::default();
        assert_eq!(ear.turn(of("gpt-6", 0)), of("gpt-6", 0));
        assert_eq!(ear.hears(), None);
        ear.hears = Some(true);
        assert_eq!(ear.turn(of("gpt-6", 2)), of("gpt-6", 2), "the core is asked again");
        assert_eq!(ear.hears(), Some(true));
        assert_eq!(ear.turn(of("gpt-6", 2)), None);
        ear.turn(of("gpt-7", 2));
        assert_eq!(ear.hears(), None);
    }
}
