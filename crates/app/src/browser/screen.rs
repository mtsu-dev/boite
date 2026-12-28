//! The screen that stays lit while the open conversation works, on a device that wants it so. The machine that runs the
//! agents has its own hold, which never lights this one.

use crate::{app::Shown, form::Form, store::Store, team::State, texts::Text};
use api::threads::{BackgroundWait, ThreadStatus};
use wasm_bindgen::prelude::wasm_bindgen;

/// The same name as the page before this one has, whose choice goes on.
const KEY: &str = "boite.keepScreenOn";
const LIT: Text = Text(
    "Keep the screen on while the open conversation works",
    "Garder l'écran allumé pendant que la conversation ouverte travaille",
);
const ABOUT: Text = Text(
    "Only on this device, while Boite is in front, connected and showing the conversation. A turn waiting for your answer (a permission or a plan) lets the screen turn off. Uses more battery.",
    "Sur cet appareil seulement, quand Boite est au premier plan, connecté et affiche la conversation. Un tour bloqué en attente de votre réponse (permission ou plan) laisse l'écran s'éteindre. Consomme plus de batterie.",
);
const REFUSED: Text = Text(
    "This device refused to keep the screen on, often because battery saver is on. Boite asks again when work starts or the app comes back.",
    "Cet appareil a refusé de garder l'écran allumé, souvent à cause de l'économiseur de batterie. Boite redemande quand le travail reprend ou que l'app revient au premier plan.",
);

#[wasm_bindgen]
extern "C" {
    /// Holds the screen, or lets it go.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn lights(wanted: bool);
    /// What became of it: `none` where a page cannot, `refused`, or nothing to say.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn lit() -> String;
}

fn is_on() -> bool {
    super::storage().and_then(|storage| storage.get_item(KEY).ok()?).is_some_and(|kept| kept == "on")
}

pub fn card(form: &mut Form) {
    let now = lit();
    if now == "none" {
        return;
    }
    let (words, theme, on) = (form.view.set.words, form.view.set.theme, is_on());
    form.card("", |form| {
        if form.switch(words.say(LIT), words.say(ABOUT), on)
            && let Some(storage) = super::storage()
        {
            let _ = if on { storage.remove_item(KEY) } else { storage.set_item(KEY, "on") };
        }
        if on && now == "refused" {
            form.note(words.say(REFUSED), theme.danger);
        }
    });
}

/// After a frame, given whether the conversation is what it showed.
pub fn tend(store: &Store, shown: Shown, is_seen: bool) {
    lights(is_seen && store.connected && is_on() && shown.thread().is_some_and(|thread| works(store, thread)));
}

/// Whether it is at work, or one that it gave work to. What waits for the person lets the screen sleep.
fn works(store: &Store, thread: api::ThreadId) -> bool {
    let Some(row) = store.thread(thread) else { return false };
    let team = store.open.as_ref().filter(|open| open.thread == thread).and_then(|open| open.team.as_ref());
    matches!(row.status, ThreadStatus::Running | ThreadStatus::Queued)
        || matches!(row.background_wait, Some(BackgroundWait::Waiting { .. }))
        || team.is_some_and(|team| team.members.iter().any(|member| member.state == State::Works))
}
