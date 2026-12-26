//! The keys that conversations hold for their agents: how each is called, how long it stays and how often it served,
//! and never what it is.

use crate::{app::Order, form::Form, secret::ERASE, sheet::Look, texts::Text, words::Words};
use api::secrets::{Held, Lifetime, Revoke, RevokeParams, SecretHeld};

pub const TITLE: Text = Text("Keys for agents", "Clés pour les agents");
const ABOUT: Text = Text(
    "Secret Drop: when an agent needs a key, a card in its conversation asks you for it, and you choose how long the agent may use it: once, for the turn, for an hour or for the conversation. The agent gets a reference, never the value. Boite keeps the key in memory only and erases it at that limit, when you revoke it here or on the card, when the conversation is archived or when Boite stops. Nothing is kept for the project. An agent can still read a file it writes the secret to; that value can then reach its provider. Masking works only inside Boite.",
    "Secret Drop\u{a0}: quand un agent a besoin d'une clé, une carte vous la demande dans sa conversation, et vous choisissez combien de temps l'agent peut s'en servir\u{a0}: une fois, pour le tour, pendant une heure ou pour la conversation. L'agent reçoit une référence, jamais la valeur. Boite garde la clé en mémoire uniquement et l'efface à cette limite, quand vous la révoquez ici ou sur la carte, quand la conversation est archivée ou à l'arrêt de Boite. Rien ne reste pour le projet. Un agent peut toujours relire un fichier dans lequel il écrit le secret\u{a0}; cette valeur peut alors parvenir à son fournisseur. Le masquage fonctionne uniquement dans Boite.",
);
const MEMORY: Text = Text(
    "Memory only. Each card sets how long the agent may use its key; stopping Boite erases them all.",
    "En mémoire uniquement. Chaque carte fixe combien de temps l'agent peut utiliser sa clé\u{a0}; l'arrêt de Boite les efface toutes.",
);
const EMPTY: Text = Text(
    "No conversation holds a key now. An agent asks for one with a card in its conversation.",
    "Aucune conversation ne détient de clé pour l'instant. Un agent en demande une par une carte dans sa conversation.",
);
const ELSEWHERE: Text = Text("Another conversation", "Une autre conversation");
const ONCE: Text = Text("one use", "un usage");
const TURN: Text = Text("until the turn ends", "jusqu'à la fin du tour");
const STAYS: Text = Text("until revoked", "jusqu'à révocation");
const UNTIL: Text = Text("until {}", "jusqu'à {}");
const USED_ONCE: Text = Text("1 use", "1 usage");
const USED: Text = Text("{} uses", "{} usages");
const REVOKE: Text = Text("Revoke", "Révoquer");

pub fn show(form: &mut Form) {
    let (words, theme, store) = (form.view.set.words, form.view.set.theme, form.view.store);
    form.about(words.say(ABOUT));
    form.card(words.say(TITLE), |form| {
        form.note(words.say(MEMORY), theme.subtle);
        match store.facts.of::<Held>() {
            None => form.wait(),
            Some(Err(reason)) => form.note(reason, theme.danger),
            Some(Ok(all)) if all.held.is_empty() => form.note(words.say(EMPTY), theme.subtle),
            Some(Ok(all)) => {
                all.held.iter().for_each(|one| form.part(one.r#ref.to_string(), true, |form| row(form, one)))
            }
        }
    });
}

fn row(form: &mut Form, held: &SecretHeld) {
    let (words, store) = (form.view.set.words, form.view.store);
    let title = store.thread(held.thread_id).map(|thread| &*thread.title).filter(|title| !title.is_empty());
    let title = title.unwrap_or(words.say(ELSEWHERE));
    let used = if held.uses == 1 { words.say(USED_ONCE).into() } else { words.fill(USED, held.uses) };
    let rect = form.told(&held.name, "", &format!("{title} · {} · {used}", limit(words, held)), 100.0);
    let mut right = rect.right();
    let pressed = form.end(&mut right, rect.center().y, (None, words.say(REVOKE)), Look::Bare);
    if pressed.on_hover_text(words.fill(ERASE, &held.name)).clicked() {
        let params = RevokeParams { thread_id: held.thread_id, r#ref: held.r#ref.clone() };
        form.orders.push(Order::tell::<Revoke>(params));
    }
}

fn limit(words: &Words, held: &SecretHeld) -> String {
    match (held.lifetime, held.expires_at) {
        (Lifetime::Once, _) => words.say(ONCE).into(),
        (Lifetime::Turn, _) => words.say(TURN).into(),
        (Lifetime::Hour, Some(until)) => words.fill(UNTIL, words.moment(until)),
        _ => words.say(STAYS).into(),
    }
}
