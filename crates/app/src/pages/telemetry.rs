//! How much of what is done with Boite its makers may count, and the deletion of what they have.

use super::{others::learned, policy, saved::Saved};
use crate::{
    app::Order,
    ask::Ask,
    facts::Fact,
    form::Form,
    sheet::Look,
    store::News,
    texts::{self, Text},
};
use api::{
    Empty, Method, Problem,
    policy::Rule,
    telemetry::{Choice, Configure, Export, Get, Mode, RetryForget, State},
};

pub const TITLE: Text = Text("Privacy and analytics", "Confidentialité et statistiques");
const ABOUT: Text = Text(
    "Enhanced analytics are optional. No messages, project names, paths, account details or recordings are collected. Your choice is counted anonymously (except turning analytics off).",
    "Les statistiques améliorées restent facultatives. Aucun message, nom de projet, chemin, compte ou enregistrement n'est collecté. Votre choix est compté anonymement (sauf pour le refus).",
);
pub const BASIC: Text = Text("Anonymous counters", "Compteurs anonymes");
const BASIC_ABOUT: Text = Text(
    "Count active installations, launches, conversations and turn outcomes. Usage identifiers change daily; a separate identifier counts active installations only.",
    "Compter les installations actives, lancements, conversations et résultats des tours. Les identifiants d'usage changent chaque jour\u{a0}; un identifiant distinct compte uniquement les installations.",
);
pub const ENHANCED: Text = Text("Enhanced analytics", "Statistiques améliorées");
const ENHANCED_ABOUT: Text = Text(
    "Share selected public models, reasoning level, speed and permission modes, durations and token volumes with a stable random installation ID. Private models are grouped as other. Turning this off requests deletion of its profile and events.",
    "Partager les modèles publics choisis, le niveau de raisonnement, les modes de vitesse et de permission, les durées et les volumes de jetons avec un identifiant aléatoire stable. Les modèles privés sont regroupés sous «\u{a0}autre\u{a0}». Désactiver demande la suppression du profil et de ses événements.",
);
const UNCONFIGURED: Text = Text(
    "This build has no analytics relay configured. Nothing is sent.",
    "Cette version n'a pas de relais statistique configuré. Rien n'est envoyé.",
);
const UNDECIDED: Text = Text("Nothing is sent until you choose.", "Rien n'est envoyé tant que vous n'avez pas choisi.");
const PENDING: Text = Text(
    "Deletion is pending. Boite retries in the background. Deletion can take a while once the relay accepts it.",
    "Suppression en attente. Boite réessaie en arrière-plan. Une fois la demande acceptée par le relais, la suppression peut prendre un moment.",
);
const EXPORT: Text = Text("Export analytics data", "Exporter mes statistiques");
const RETRY: Text = Text("Retry deletion", "Réessayer la suppression");

pub fn show(form: &mut Form) {
    form.about(form.view.set.words.say(ABOUT));
    learned::<Get>(form, TITLE, card);
}

fn card(form: &mut Form, now: &State) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    if !now.configured {
        form.note(words.say(UNCONFIGURED), theme.muted);
    } else if now.undecided {
        form.note(words.say(UNDECIDED), theme.muted);
    }
    // The administrator may allow none of it, or the counters at most.
    let none = policy::forbids(form.view.store, Rule::Analytics);
    let lock = |form: &Form| policy::lock(&form.view, &[Rule::Analytics]);
    let is_on = now.mode != Mode::Off;
    form.lock(lock(form).filter(|_| none));
    form.about(words.say(BASIC_ABOUT));
    if form.switch(words.say(BASIC), "", is_on) {
        choose(form, if is_on { Mode::Off } else { Mode::Basic });
    }
    let is_on = now.mode == Mode::Enhanced;
    form.part("enhanced", true, |form| {
        form.lock(lock(form));
        form.about(words.say(ENHANCED_ABOUT));
        if form.switch(words.say(ENHANCED), "", is_on) {
            choose(form, if is_on { Mode::Basic } else { Mode::Enhanced });
        }
    });
    if now.pending_deletion {
        form.note(words.say(PENDING), theme.muted);
    }
    // Without a relay there is nothing there to have or to delete.
    if is_on && now.configured {
        let saved = Saved::of(form, "telemetry");
        form.part("export", !saved.is_busy(), |form| {
            if form.button(words.say(EXPORT), "", words.say(texts::EXPORT), Look::Outline) {
                let text = |all| serde_json::to_string_pretty(&all).unwrap_or_default();
                form.orders.push(saved.save::<Export>(Empty {}, "boite-telemetry.json", text));
            }
        });
        saved.show(form);
    }
    if now.pending_deletion && now.configured && !none {
        form.part("retry", true, |form| {
            if form.button(words.say(RETRY), "", words.say(texts::RETRY), Look::Outline) {
                form.orders.push(asks::<RetryForget>(Empty {}));
            }
        });
    }
}

fn choose(form: &mut Form, mode: Mode) {
    // A refusal is never counted.
    form.orders.push(asks::<Configure>(Choice { mode, count_choice: mode != Mode::Off }));
}

/// Has the core do something that it answers with how it stands now.
fn asks<M: Method<Params: Clone + Sync, Answer = State>>(params: M::Params) -> Order {
    Order::Ask(Ask::of::<M>(params, |answer: Result<State, Problem>| match answer {
        Ok(state) => News::Learned(Fact::of::<Get>(Ok(state))),
        Err(problem) => News::Refused(problem.message),
    }))
}
