//! What holds for every mochi of the machine.

use super::runs;
use crate::{
    app::Order,
    desk::{Wish, sure::Sure},
    form::{Field, Form, hand, keep},
    pages::worktrees::{CHOOSE, Found, choose},
    sheet::Look,
    store::News,
    texts::{FOLDER_HERE, Text},
};
use api::{
    Empty,
    core::Shutdown,
    mochis::{Get, Limits, Root, RootParams, SetLimits, SetRoot},
};
use egui::Id;
use std::sync::PoisonError;

pub const ENGINE: Text = Text("Engine settings", "Réglages du moteur");
const HINT: Text = Text(
    "Closing this page leaves mochis working on the connected core.",
    "Fermer cette page laisse les mochis travailler sur le moteur connecté.",
);
const PAUSE: Text = Text("Pause every mochi", "Mettre tous les mochis en pause");
const PAUSE_HINT: Text = Text(
    "No routine or event wakes a mochi on this core. You can still write to them.",
    "Aucune routine ni aucun événement ne réveille un mochi de ce moteur. Vous pouvez toujours leur écrire.",
);
const BRAINS: Text = Text("Brain folder", "Dossier des cerveaux");
const BRAINS_HINT: Text = Text(
    "Where every mochi keeps its instructions and notes on this machine. Changing it moves them all.",
    "Où chaque mochi garde ses instructions et ses notes sur cette machine. Le changer les déplace tous.",
);
const BRAINS_DEFAULT: Text = Text("Default, in Boite's data folder", "Par défaut, dans le dossier de données de Boite");
const MOVE: Text = Text("Move brains here", "Déplacer les cerveaux ici");
const TO_DEFAULT: Text = Text("Use default", "Utiliser le dossier par défaut");
const STOP: Text = Text("Stop the engine", "Arrêter le moteur");
const STOP_HINT: Text = Text(
    "Stops every mochi on this core and disconnects its clients.",
    "Arrête tous les mochis de ce moteur et déconnecte ses clients.",
);
const STOP_IT: Text = Text("Stop this core", "Arrêter ce moteur");
const STOP_BODY: Text = Text(
    "Stops all work on this core and disconnects its clients. Reopen Boite on the host to start the core again.",
    "Arrête tout le travail de ce moteur et déconnecte ses clients. Rouvrez Boite sur la machine hôte pour redémarrer le moteur.",
);

pub fn show(form: &mut Form) {
    let words = form.view.set.words;
    let Some(known) = form.view.store.facts.known::<Get>() else {
        return form.wait();
    };
    let paused = known.limits.paused;
    form.card(words.say(runs::ENGINE), |form| {
        form.note(words.say(HINT), form.view.set.theme.muted);
        if form.switch(words.say(PAUSE), words.say(PAUSE_HINT), paused) {
            form.orders.push(Order::tell::<SetLimits>(Limits { paused: !paused }));
        }
    });
    runs::every_account(form, known);
    form.about(words.say(BRAINS_HINT));
    form.card(words.say(BRAINS), |form| brains(form, &known.brain_root));
    form.card("", |form| {
        if form.button(words.say(STOP), words.say(STOP_HINT), words.say(STOP_IT), Look::Outline) {
            // This window would start another one: it goes as well.
            let stops = Order::ask::<Shutdown>(Empty {}, |_| News::Then(Box::new(Order::Desk(Wish::Leave))));
            let sure = Sure::of(words.say(STOP_IT).into(), words.say(STOP_BODY).into(), STOP_IT, stops);
            form.orders.push(Order::Sure(Box::new(sure)));
        }
    });
}

/// Where their folders are. What the core refuses stays written.
fn brains(form: &mut Form, root: &Root) {
    let words = form.view.set.words;
    let name = words.say(FOLDER_HERE);
    let about = if root.custom { "" } else { words.say(BRAINS_DEFAULT) };
    let look = Field { wide: 380.0, ..Field::default() };
    let id = Id::unique("folder of the brains");
    let found: Found = hand(form.ui.ctx(), form.view.store, id);
    // What is chosen is only written there: its button moves them.
    if let Some(folder) = found.lock().unwrap_or_else(PoisonError::into_inner).take() {
        form.put_back(name, folder.to_string_lossy().into());
    }
    if let Some(path) = form.sends(name, about, &root.path, look, words.say(MOVE)).filter(|path| !path.is_empty()) {
        let mark = form.entrust(name);
        form.orders.push(Order::hands::<SetRoot>(mark, RootParams { path: Some(path) }, |_| News::Done));
    }
    // The window of the system shows the folders of this computer alone.
    if !form.view.store.afar && form.button("", "", words.say(CHOOSE), Look::Outline) {
        form.orders.push(choose(&found));
    }
    keep(form.ui.ctx(), form.view.store, id, found);
    if root.custom && form.button("", "", words.say(TO_DEFAULT), Look::Bare) {
        form.orders.push(Order::tell::<SetRoot>(RootParams { path: None }));
    }
}
