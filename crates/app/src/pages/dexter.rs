//! The key of the server that moves a mouse for the agents. The core keeps it, and only says whether it has one.

use crate::{
    app::Order,
    facts::{Fact, Mark},
    form::{Field, Form},
    store::News,
    texts::Text,
};
use api::{
    core::Overheard,
    desktop::{PointerKey, PointerKeyParams},
};

const KEY: Text = Text("Server key", "Clé du serveur");
const ABOUT: Text = Text(
    "The DEXTER_SERVER_KEY the server was started with. Kept on this machine in a file only you can read, never shown again or given to agents.",
    "La DEXTER_SERVER_KEY avec laquelle le serveur a été lancé. Gardée sur cette machine dans un fichier que vous seul pouvez lire, jamais réaffichée ni donnée aux agents.",
);
const SAVED: Text = Text("A key is saved", "Une clé est enregistrée");
const NONE: Text = Text("No key saved", "Aucune clé enregistrée");
const SAVE: Text = Text("Save key", "Enregistrer la clé");
const REMOVE: Text = Text("Remove key", "Retirer la clé");

pub fn key(form: &mut Form) {
    let words = form.view.set.words;
    let is_saved = form.view.store.facts.known::<PointerKey>().is_some_and(|answer| answer.key_saved);
    let name = words.say(KEY);
    form.about(words.say(ABOUT));
    let hint = words.say(if is_saved { SAVED } else { NONE });
    let field = Field { wide: 380.0, secret: true, hint, ..Field::default() };
    let (link, mut typed) = (form.view.store.link, false);
    form.part("key", link != Some(Overheard::Anywhere), |form| {
        if let Some(key) = form.sends(name, "", "", field, words.say(SAVE)) {
            let mark = form.entrust(name);
            save(form, mark, Some(key.trim().into()));
        }
        typed = form.held(name).is_some_and(|key| !key.is_empty());
    });
    form.overheard(link, typed);
    if is_saved && form.sure(words.say(SAVED), words.say(REMOVE)) {
        save(form, Mark::next(), None);
    }
}

fn save(form: &mut Form, mark: Mark, key: Option<String>) {
    let params = PointerKeyParams { key: Some(key) };
    let kept = |answer| News::Learned(Fact::of::<PointerKey>(Ok(answer)));
    form.orders.push(Order::hands::<PointerKey>(mark, params, kept));
}
