//! The Voice page: the microphone of this device, then what the core listens with: a model on its machine, or a service
//! that is paid with a key.

mod input;
mod keys;
mod models;
mod sent;
mod state;

use crate::{
    app::Order,
    ask::Ask,
    facts::Mark,
    form::{Field, Form},
    link::Link,
    store::News,
    texts::{RETRY, Text},
    voice,
};
use api::{
    Empty,
    speech::{Config, Engine, Read, ReadConfig, Status},
};
use input::Input;
pub use sent::Configure;
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};

const ENGINE: Text = Text("Engine", "Moteur");
const ENGINE_ABOUT: Text = Text(
    "For dictation, Local keeps audio on this machine. API sends audio to Groq or OpenRouter with your key.",
    "Pour la dictée, Local garde le son sur cette machine. API envoie le son à Groq ou OpenRouter avec votre clé.",
);
const LANGUAGE: Text = Text("Language", "Langue");
const LANGUAGE_ABOUT: Text = Text(
    "Empty detects the language. A two-letter code such as en or fr fixes it. The Cohere models cannot detect it: when this is empty, they use the app's language.",
    "Vide, la langue est détectée. Un code à deux lettres comme en ou fr la fixe. Les modèles Cohere ne savent pas la détecter\u{a0}: vide, ils prennent la langue de l'app.",
);
const LANGUAGE_WRONG: Text = Text(
    "Use a two-letter language code such as en or fr, or leave it empty for Auto.",
    "Indiquez un code de langue à deux lettres, comme en ou fr, ou laissez vide pour Automatique.",
);
const AUTO: Text = Text("Auto", "Automatique");
const UNREAD: Text = Text("Voice settings could not be loaded", "Les réglages Voix n'ont pas pu être chargés");

#[derive(Default)]
pub struct Voice {
    pub input: Input,
    models: models::Models,
    sent: sent::Sent,
    /// When the core was last asked how far a download is, and whether one ran.
    asked: f64,
    ran: bool,
    /// What was written and cannot be: under which field, and why.
    wrong: Option<(&'static str, Text)>,
}

/// The settings with the keys that a person has just pasted: [`speech::ConfigureParams`] is only what the core reads.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Configured {
    #[serde(flatten)]
    config: Config,
    #[serde(skip_serializing_if = "Option::is_none")]
    groq_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    openrouter_key: Option<String>,
    /// Says whether the core took the key, which stays in its field until then.
    #[serde(skip)]
    mark: Option<Mark>,
}

impl Configured {
    /// The same settings, with a model on this machine to listen with.
    pub fn local(config: &Config) -> Self {
        Self { config: Config { engine: Engine::Local, ..config.clone() }, ..Self::default() }
    }
}

pub fn asks() -> Vec<Ask> {
    vec![
        Ask::learn::<Read>(Empty {}),
        Ask::learn::<ReadConfig>(Empty {}),
        Ask::by("microphones", |link| link.aside(|| News::Microphones(voice::names()))),
    ]
}

impl Voice {
    /// The page closes.
    pub fn leave(&mut self, link: &Link) {
        self.input.stop();
        self.sent.leave(link);
    }

    pub fn show(&mut self, form: &mut Form) {
        form.card("", |form| self.input.show(form));
        self.sent.follow(form);
        let (facts, sent) = (&form.view.store.facts, self.sent.config());
        match (sent.as_ref().map(Ok).or_else(|| facts.of::<ReadConfig>()), facts.of::<Read>()) {
            (Some(Ok(config)), Some(Ok(status))) => self.engine(form, config, status),
            (Some(Err(reason)), _) | (_, Some(Err(reason))) => form.card("", |form| {
                let words = form.view.set.words;
                if form.does(words.say(UNREAD), reason, words.say(RETRY)) {
                    form.orders.extend(asks().into_iter().map(Order::Ask));
                }
            }),
            _ => form.card("", |form| form.wait()),
        }
    }

    /// What the core listens with. All that changes in a frame goes in one request: it writes the settings whole.
    fn engine(&mut self, form: &mut Form, config: &Config, status: &Status) {
        let words = form.view.set.words;
        self.follow(form, status);
        let mut to = Configured { config: config.clone(), ..Configured::default() };
        let mut mends = false;
        form.card("", |form| mends = state::show(form, config, status));
        form.card("", |form| {
            let engines = [(Engine::Local, "Local".to_string()), (Engine::Api, "API".into())];
            form.about(words.say(ENGINE_ABOUT));
            let engine = form.pick(words.say(ENGINE), "", &engines, config.engine);
            to.config.engine = engine.unwrap_or(config.engine);
            self.language(form, &mut to.config.language);
        });
        match config.engine {
            Engine::Local => {
                form.about(words.say(models::ABOUT));
                form.card(words.say(crate::texts::MODEL), |form| self.models.show(form, status, &mut to.config));
            }
            Engine::Api => form.card("", |form| keys::show(form, status, &mut to, &mut self.wrong)),
        }
        if mends || to.config != *config || to.groq_key.is_some() || to.openrouter_key.is_some() {
            self.sent.send(form.orders, to);
        }
    }

    fn language(&mut self, form: &mut Form, language: &mut String) {
        let (set, name) = (form.view.set, "language");
        let look = Field { wide: 120.0, hint: set.words.say(AUTO), ..Field::default() };
        form.about(set.words.say(LANGUAGE_ABOUT));
        if let Some(text) = form.field(set.words.say(LANGUAGE), "", language, look) {
            let text = text.trim().to_lowercase();
            if text.is_empty() || (text.len() == 2 && text.bytes().all(|letter| letter.is_ascii_lowercase())) {
                (*language, self.wrong) = (text, None);
            } else {
                self.wrong = Some((name, LANGUAGE_WRONG));
            }
        }
        if let Some((_, why)) = self.wrong.filter(|(of, _)| *of == name) {
            form.note(set.words.say(why), set.theme.danger);
        }
    }

    /// No event says how far a download is: the core is asked each second, only while one runs.
    fn follow(&mut self, form: &mut Form, status: &Status) {
        let runs = status.models.installing;
        // The model that has come is the one in use.
        if mem::replace(&mut self.ran, runs) && !runs {
            form.orders.push(Order::learn::<ReadConfig>(Empty {}));
        }
        if runs {
            let now = form.ui.input(|input| input.time);
            if now >= self.asked + 1.0 {
                self.asked = now;
                form.orders.push(Order::learn::<Read>(Empty {}));
            }
            form.ui.request_repaint_after(Duration::from_secs_f64((self.asked + 1.0 - now).max(0.05)));
        }
    }
}
