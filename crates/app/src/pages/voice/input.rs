//! The microphone of this device: whether the window has a voice button, which microphone it opens, and a try of it.

use crate::{
    app::Order,
    form::{self, Form, LINE},
    popover::meter,
    sheet::Look,
    texts::{MIC_WAITS, RAW_AUDIO, Text},
    voice::{self, Microphone, Trouble, loudness},
};
use egui::vec2;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

const ENABLED: Text = Text("Voice notes and dictation", "Notes vocales et dictée");
const ENABLED_ABOUT: Text = Text(
    "Show the voice button beside Send on this device.",
    "Afficher le bouton vocal à côté du bouton Envoyer sur cet appareil.",
);
const ENABLED_UNDER: Text = Text(
    "Record a note or dictate text beside Send",
    "Enregistrez une note ou dictez du texte à côté du bouton Envoyer",
);
const RAW_ABOUT: Text = Text(
    "Attach a recording instead of transcribing it when the model supports audio. The model hears your tone as well as your words.",
    "Joindre l'enregistrement au lieu de le transcrire quand le modèle accepte le son. Le modèle entend votre ton en plus de vos mots.",
);
const MICROPHONE: Text = Text("Microphone", "Microphone");
const DEFAULT: Text = Text("System default", "Micro par défaut du système");
const LEVEL: Text = Text("Microphone input level", "Niveau sonore du micro");
const SPEAK: Text = Text(
    "Speak to check the level. This test stays on your device.",
    "Parlez pour vérifier le niveau. Ce test reste sur votre appareil.",
);
const TEST: Text = Text("Test microphone", "Tester le micro");
const STOP: Text = Text("Stop test", "Arrêter le test");

/// Speech is far from as loud as it can be.
const LOUD: f32 = 8.0;

#[derive(Default)]
pub struct Input {
    /// The microphones of this machine, once it listed them.
    pub names: Option<Vec<String>>,
    test: Option<Test>,
}

/// A microphone that is only listened to for how loud it is.
struct Test {
    /// Nothing until the microphone gives a sound.
    heard: Arc<Mutex<Result<Option<f32>, Trouble>>>,
    _microphone: Microphone,
}

impl Test {
    fn of(name: &str) -> Self {
        let heard = Arc::new(Mutex::new(Ok(None)));
        let to = heard.clone();
        let hear = move |piece: Result<voice::Piece, Trouble>| {
            let now = piece.map(|piece| Some((loudness(piece.samples.into_iter()) * LOUD).min(1.0)));
            *to.lock().unwrap_or_else(PoisonError::into_inner) = now;
            now.is_ok()
        };
        Self { heard, _microphone: Microphone::open(name, hear) }
    }

    fn level(&self) -> Result<Option<f32>, Trouble> {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Input {
    /// Whether a person tries the microphone.
    pub const fn is_tried(&self) -> bool {
        self.test.is_some()
    }

    /// Lets go of the microphone: nobody sees how loud it is any more.
    pub fn stop(&mut self) {
        self.test = None;
    }

    pub fn show(&mut self, form: &mut Form) {
        let (set, words) = (form.view.set, form.view.set.words);
        let kept = form.view.store.settings.get("window").and_then(|window| window.get("voice"));
        let on = kept.and_then(|voice| voice["enabled"].as_bool()).unwrap_or(true);
        form.about(words.say(ENABLED_ABOUT));
        if form.switch(words.say(ENABLED), words.say(ENABLED_UNDER), on) {
            form.orders.push(Order::Set("window.voice.enabled", json!(!on)));
        }
        if !on {
            return self.stop();
        }
        let tried = form.view.store.settings.get("window").and_then(|window| window["experiments"].as_array());
        if tried.is_some_and(|tried| tried.iter().any(|one| one == "rawAudio")) {
            let raw = kept.and_then(|voice| voice["raw"].as_bool()).unwrap_or(true);
            if form.switch(words.say(RAW_AUDIO), words.say(RAW_ABOUT), raw) {
                form.orders.push(Order::Set("window.voice.raw", json!(!raw)));
            }
        }
        let chosen = kept.and_then(|voice| voice["microphone"].as_str()).unwrap_or_default();
        let known = self.names.as_deref().unwrap_or_default();
        let away = !chosen.is_empty() && !known.iter().any(|name| name == chosen);
        let all = [""].into_iter().chain(known.iter().map(|name| &**name)).chain(away.then_some(chosen));
        let shown = |name: &str| if name.is_empty() { words.say(DEFAULT).into() } else { name.to_string() };
        let all: Vec<_> = all.map(|name| (name, shown(name))).collect();
        if let Some(name) = form.menu(words.say(MICROPHONE), "", &all, chosen) {
            form.orders.push(Order::Set("window.voice.microphone", Value::from(name)));
            self.test = None;
        }
        if away && self.names.is_some() {
            form.note(words.say(Trouble::Away.text()), set.theme.danger);
        }
        self.try_out(form, chosen);
    }

    /// How loud the microphone is, while a person tries it.
    fn try_out(&mut self, form: &mut Form, name: &str) {
        let (set, words) = (form.view.set, form.view.set.words);
        if form.ui.input(|input| input.viewport().minimized == Some(true)) {
            self.stop();
        }
        let level = self.test.as_ref().map(Test::level);
        let runs = matches!(level, Some(Ok(_)));
        let does = words.say(if runs { STOP } else { TEST });
        let rect = form.room(LINE);
        let button = rect.with_max_x(rect.left() + form::button_wide(set, does));
        if form::button(form.ui, set, button, ("", does), Look::Outline) {
            self.test = (!runs).then(|| Test::of(name));
            form.ui.request_repaint();
        }
        let track = rect.with_min_x(button.right() + 16.0).shrink2(vec2(0.0, LINE / 2.0 - 4.0));
        let share = level.and_then(Result::ok).flatten().unwrap_or_default();
        meter(form.ui, set.theme, track, share, set.theme.accent, words.say(LEVEL));
        match level {
            None => {}
            Some(Ok(heard)) => {
                form.note(words.say(heard.map_or(MIC_WAITS, |_| SPEAK)), set.theme.muted);
                form.ui.request_repaint_after(Duration::from_millis(33));
            }
            Some(Err(trouble)) => form.note(words.say(trouble.text()), set.theme.danger),
        }
    }
}
