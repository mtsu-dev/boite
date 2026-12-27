//! The services that are paid to listen: which one is asked first, and the key of each.

use super::Configured;
use crate::{
    facts::Mark,
    form::{self, CONTROL, Field, Form, Sent},
    sheet::Look,
    texts::{self, PROVIDER, Text},
};
use api::speech::{KeyState, Service, Status};
use egui::{Rect, pos2, vec2};

const PROVIDER_ABOUT: Text = Text(
    "Both run Whisper Large v3 Turbo. Keys stay on this core.",
    "Les deux font tourner Whisper Large v3 Turbo. Les clés restent sur ce cœur.",
);
const KEY: Text = Text("{} key", "Clé {}");
const SAVED: Text = Text("Saved", "Enregistrée");
const REFUSED: Text = Text("Refused by the provider", "Refusée par le fournisseur");
const PASTE: Text = Text("Paste a key", "Collez une clé");
const REPLACE: Text = Text("Paste a new key to replace it", "Collez une nouvelle clé pour la remplacer");
const LONG: Text = Text("A key is at most 512 characters.", "Une clé fait au plus 512 caractères.");
const SPACES: Text = Text("A key has no spaces or line breaks.", "Une clé ne contient ni espace ni retour à la ligne.");
const FALLBACK: Text = Text("Fall back to the other provider", "Passer à l'autre fournisseur");
const FALLBACK_ABOUT: Text = Text(
    "When the first provider fails. Needs both keys. Local never falls back to an API.",
    "Quand le premier échoue. Demande les deux clés. Le mode local ne passe jamais par une API.",
);
const NEEDS_BOTH: Text = Text("Save both keys to turn this on.", "Enregistrez les deux clés pour l'activer.");

/// A key, or nothing in its place, and the mark under which it goes.
type Lent = (String, Mark);

pub const fn named(service: Service) -> &'static str {
    match service {
        Service::Groq => "Groq",
        Service::Openrouter => "OpenRouter",
    }
}

/// Whether the key of a service is kept, and what the service made of it.
pub const fn key(status: &Status, of: Service) -> (bool, KeyState) {
    match of {
        Service::Groq => (status.groq_key_set, status.groq_key_state),
        Service::Openrouter => (status.openrouter_key_set, status.openrouter_key_state),
    }
}

/// Who is paid to listen, and with which key.
pub fn show(form: &mut Form, status: &Status, to: &mut Configured, wrong: &mut Option<(&'static str, Text)>) {
    let words = form.view.set.words;
    let all = [Service::Groq, Service::Openrouter].map(|one| (one, named(one).to_string()));
    let at = to.config.api_provider;
    form.about(words.say(PROVIDER_ABOUT));
    let chosen = form.pick(words.say(PROVIDER), "", &all, at);
    to.config.api_provider = chosen.unwrap_or(at);
    let groq = lent(form, status, Service::Groq, wrong);
    let openrouter = lent(form, status, Service::Openrouter, wrong);
    to.mark = groq.as_ref().or(openrouter.as_ref()).map(|(_, mark)| *mark);
    to.groq_key = groq.map(|(key, _)| key);
    to.openrouter_key = openrouter.map(|(key, _)| key);
    let (both, on) = (status.groq_key_set && status.openrouter_key_set, to.config.fallback);
    form.part("fallback", both || on, |form| {
        form.about(words.say(FALLBACK_ABOUT));
        if form.switch(words.say(FALLBACK), if both { "" } else { words.say(NEEDS_BOTH) }, on) {
            to.config.fallback = !on;
        }
    });
    // The other one has nothing to be asked with any more.
    let gone = |key: &Option<String>| key.as_ref().is_some_and(String::is_empty);
    to.config.fallback &= !gone(&to.groq_key) && !gone(&to.openrouter_key);
}

/// The line of a key: what a person pasted and sent, or nothing in it when they take it away.
fn lent(form: &mut Form, status: &Status, of: Service, wrong: &mut Option<(&'static str, Text)>) -> Option<Lent> {
    let (set, words) = (form.view.set, form.view.set.words);
    let (has, state) = key(status, of);
    let name = words.fill(KEY, named(of));
    let under = match state {
        _ if !has => "",
        KeyState::Rejected => words.say(REFUSED),
        KeyState::Working | KeyState::Unchecked => words.say(SAVED),
    };
    let look = Field { hint: words.say(if has { REPLACE } else { PASTE }), secret: true, ..Field::default() };
    let writes = form.held(&name).is_some_and(|text| !text.trim().is_empty());
    let (saves, removes) = ((&*name, words.say(texts::SAVE)), (&*name, words.say(texts::REMOVE)));
    let wide = match () {
        () if writes => form::button_wide(set, saves.1) + 8.0,
        () if has => form::sure_wide(form.ui, set, removes) + 8.0,
        () => 0.0,
    };
    let rect = form.line(&name, under, look.wide + wide);
    let place = Rect::from_min_size(pos2(rect.left(), rect.center().y - CONTROL / 2.0), vec2(look.wide, CONTROL));
    let end = rect.with_min_x(place.right() + 8.0);
    let goes = writes && form::button(form.ui, set, end, saves, Look::Outline);
    if !writes && has && form::sure_button(form.ui, set, end, removes) {
        return Some((String::new(), Mark::next()));
    }
    let sent = form.sends_at(place, &name, "", look, goes);
    if let Sent::Goes(key) = &sent {
        let why = if key.len() > 512 { Some(LONG) } else { key.contains(char::is_whitespace).then_some(SPACES) };
        *wrong = why.map(|why| (named(of), why));
    }
    if let Some((_, why)) = wrong.filter(|(name, _)| *name == named(of)) {
        form.note(words.say(why), set.theme.danger);
        return None;
    }
    match sent {
        Sent::Goes(key) => Some((key, form.entrust(&name))),
        Sent::Nothing | Sent::Same | Sent::Taken => None,
    }
}
