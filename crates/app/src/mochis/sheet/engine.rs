//! What holds for every mochi of the machine.

use super::runs;
use crate::{app::Order, form::Form, texts::Text};
use api::mochis::{Get, Limits, SetLimits};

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
}
