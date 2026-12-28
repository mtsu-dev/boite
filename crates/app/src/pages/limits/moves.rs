//! What Douane can take of the sign-ins and keys of this machine: which of them, and what became of each.

use crate::{
    app::Order,
    facts::{Facts, Mark},
    form::{Field, Form, hand, keep},
    sheet::Look,
    texts::Text,
    theme::icon,
    words::Words,
};
use api::gateway::{Handed, Item, ItemKind, Move, MoveParams, MovePlan, Outcome, Plan, PlanParams, Reason, Whose};
use egui::Id;
use std::collections::HashSet;

const OPEN: Text = Text("Move my connections to Douane", "Déplacer mes connexions vers Douane");
const HINT: Text = Text(
    "Douane takes the sign-ins and API keys this machine already has, so nobody signs in again or pastes a key.",
    "Douane reprend les connexions et les clés API que cette machine a déjà\u{a0}: personne ne se reconnecte ni ne recolle de clé.",
);
const INTRO: Text = Text(
    "Claude, Codex and Grok sign-ins move: their tokens rotate, so once Douane holds one it serves that agent through the gateway and this machine's copy stops working. Turning the gateway off later means signing in again here. API keys are copied as they are.",
    "Les connexions Claude, Codex et Grok sont déplacées\u{a0}: leurs jetons changent à chaque renouvellement, donc dès que Douane en tient une, il sert cet agent par la passerelle et la copie de cette machine ne marche plus. Désactiver la passerelle plus tard oblige à se reconnecter ici. Les clés API sont copiées telles quelles.",
);
const EMPTY: Text = Text("Nothing here that Douane can take.", "Rien ici que Douane puisse reprendre.");
const TOKEN: Text = Text("Management token (optional)", "Jeton de gestion (facultatif)");
const TOKEN_HINT: Text = Text(
    "Only for a Douane whose admin API asks for one. It stays on this machine and is never shown again.",
    "Seulement pour un Douane dont l'API d'administration en demande un. Il reste sur cette machine et n'est plus jamais affiché.",
);
const TOKEN_SAVED: Text = Text(
    "A management token is saved; leave empty to keep it.",
    "Un jeton de gestion est enregistré\u{a0}; laissez vide pour le garder.",
);
const FORGET: Text = Text("Remove saved token", "Retirer le jeton enregistré");
const CONFIRM: Text = Text("Move {}", "Déplacer {}");
const FAILED: Text = Text("Could not move: {}", "Déplacement impossible\u{a0}: {}");
const LOGIN: Text = Text("{} sign-in", "Connexion {}");
const COPILOT: Text = Text("GitHub Copilot sign-in", "Connexion GitHub Copilot");
const ENDPOINT: Text = Text("{} API key", "Clé API {}");
const OPENCODE_GO: Text = Text("OpenCode Go key", "Clé OpenCode Go");
const ROUTE: Text = Text("served as {}", "servie comme {}");

/// What a person chose here, and what they asked for.
#[derive(Clone, Default)]
struct Moving {
    /// The question of what there is to move.
    asked: Option<Mark>,
    /// Those that stay: all that can move does, until a person says no.
    stays: HashSet<String>,
    /// The saved token goes away with the next move.
    forgets: bool,
    sent: Option<Mark>,
    /// Whether the move that was sent saves a token or takes the saved one away, when it does either.
    token: Option<bool>,
    /// The same of the last one that was done: the plan is from before it.
    saved: Option<bool>,
    /// What became of each of those that went.
    outcomes: Vec<Outcome>,
}

impl Moving {
    fn outcome(&self, id: &str) -> Option<&Outcome> {
        self.outcomes.iter().find(|one| one.id == id)
    }

    /// One that Douane has is not given twice.
    fn is_settled(&self, id: &str) -> bool {
        self.outcome(id).is_some_and(|one| matches!(one.outcome, Handed::Moved | Handed::Present))
    }

    fn left(&self, plan: &Plan) -> Vec<String> {
        let goes = |item: &&Item| item.movable && !self.stays.contains(&item.id) && !self.is_settled(&item.id);
        plan.items.iter().filter(goes).map(|item| item.id.clone()).collect()
    }

    /// Takes in what the core says of the last move.
    fn hear(&mut self, form: &mut Form) {
        let Some(Ok(moved)) = self.sent.and_then(|sent| form.view.store.facts.to::<Move>(sent)) else { return };
        self.outcomes.retain(|old| moved.outcomes.iter().all(|new| new.id != old.id));
        self.outcomes.extend(moved.outcomes.iter().cloned());
        (self.sent, self.forgets) = (None, false);
        if let Some(saves) = self.token.take() {
            self.saved = Some(saves);
            form.part("token", true, |form| form.forget(form.view.set.words.say(TOKEN)));
        }
    }

    /// Whether what became of the last move is still to be shown.
    fn is_away(&self, facts: &Facts) -> bool {
        self.sent.is_some_and(|sent| !matches!(facts.to::<Move>(sent), Some(Err(_))))
    }
}

/// Under the gateway, once it is a Douane.
pub fn show(form: &mut Form) {
    if form.view.store.features.get("gatewayMove").and_then(serde_json::Value::as_bool) != Some(true) {
        return;
    }
    let (words, theme, id) = (form.view.set.words, form.view.set.theme, Id::unique("moves to the gateway"));
    let mut moving: Moving = hand(form.ui.ctx(), form.view.store, id);
    if !form.unfold(words.say(OPEN)) {
        // It is read again the next time: another account may have signed in meanwhile.
        if !moving.is_away(&form.view.store.facts) {
            keep(form.ui.ctx(), form.view.store, id, Moving::default());
        }
        return;
    }
    let asked = *moving.asked.get_or_insert_with(|| {
        let mark = Mark::next();
        form.orders.push(Order::learn_to::<MovePlan>(mark, PlanParams { target: Whose::Proxy }));
        mark
    });
    moving.hear(form);
    form.remark(words.say(HINT), theme.muted);
    form.remark(words.say(INTRO), theme.muted);
    match form.view.store.facts.to::<MovePlan>(asked) {
        None => form.wait(),
        Some(Err(problem)) => form.note(&words.fill(FAILED, problem), theme.danger),
        Some(Ok(plan)) if plan.items.is_empty() => form.note(words.say(EMPTY), theme.muted),
        Some(Ok(plan)) => list(form, &mut moving, plan),
    }
    keep(form.ui.ctx(), form.view.store, id, moving);
}

fn list(form: &mut Form, moving: &mut Moving, plan: &Plan) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let is_busy = moving.sent.is_some_and(|sent| form.view.store.facts.to::<Move>(sent).is_none());
    for item in &plan.items {
        form.part(&item.id, !is_busy, |form| row(form, moving, item));
    }
    if !plan.items.iter().any(|item| item.movable) {
        return;
    }
    let is_saved = moving.saved.unwrap_or(plan.management_token);
    form.part("token", !is_busy && !moving.forgets, |form| {
        let about = words.say(if is_saved { TOKEN_SAVED } else { TOKEN_HINT });
        let look = Field { wide: 300.0, secret: true, stays: true, ..Field::default() };
        form.field(words.say(TOKEN), about, "", look);
    });
    if is_saved {
        form.part("forget", !is_busy, |form| {
            if form.switch(words.say(FORGET), "", moving.forgets) {
                moving.forgets = !moving.forgets;
            }
        });
    }
    if let Some(Err(problem)) = moving.sent.and_then(|sent| form.view.store.facts.to::<Move>(sent)) {
        form.note(&words.fill(FAILED, problem), theme.danger);
    }
    let ids = moving.left(plan);
    let mut goes = false;
    form.part("move", !ids.is_empty() && !is_busy, |form| {
        let line = form.more(56.0);
        let does = words.fill(CONFIRM, ids.len());
        goes = form.end(&mut line.right(), line.center().y, (Some(icon::ARROW_RIGHT), &does), Look::Primary).clicked();
    });
    if goes {
        let mut token = String::new();
        form.part("token", true, |form| {
            token = form.held(words.say(TOKEN)).unwrap_or_default().trim().into();
        });
        let management_token = if moving.forgets { Some(None) } else { (!token.is_empty()).then_some(Some(token)) };
        let mark = Mark::next();
        moving.sent = Some(mark);
        moving.token = management_token.as_ref().map(Option::is_some);
        form.orders.push(Order::learn_to::<Move>(mark, MoveParams { ids, management_token, target: Whose::Proxy }));
    }
}

/// One of them: whether it goes, or why it cannot, or what became of it.
fn row(form: &mut Form, moving: &mut Moving, item: &Item) {
    let (words, theme, store) = (form.view.set.words, form.view.set.theme, form.view.store);
    let account = store.accounts.iter().find(|account| account.id == item.account_id);
    let route = item.route.as_ref().map(|route| words.fill(ROUTE, route));
    let under = account.map(|account| account.label.clone()).into_iter().chain(route).filter(|part| !part.is_empty());
    let under = under.collect::<Vec<_>>().join(" · ");
    let name = title(form, item);
    if let Some(outcome) = moving.outcome(&item.id).filter(|_| !moving.stays.contains(&item.id)) {
        let is_bad = matches!(outcome.outcome, Handed::Refused | Handed::Missing);
        let ink = if is_bad { theme.danger } else { theme.success };
        return form.outcome(&name, &under, (&became(words, outcome), ink));
    }
    if !item.movable {
        let why = item.reason.map_or("", |reason| words.say(why(reason)));
        return form.outcome(&name, &under, (why, theme.muted));
    }
    let goes = !moving.stays.contains(&item.id);
    if form.switch(&name, &under, goes) {
        if goes {
            moving.stays.insert(item.id.clone());
        } else {
            moving.stays.remove(&item.id);
        }
    }
}

fn title(form: &Form, item: &Item) -> String {
    let words = form.view.set.words;
    let agent = || form.view.store.provider(&item.provider_id).map_or(&*item.provider_id, |agent| &*agent.name);
    match item.kind {
        ItemKind::Copilot => words.say(COPILOT).into(),
        ItemKind::OpencodeGo => words.say(OPENCODE_GO).into(),
        ItemKind::Endpoint => words.fill(ENDPOINT, item.source.as_ref().map_or(&*item.id, |source| &*source.name)),
        ItemKind::Login => words.fill(LOGIN, agent()),
    }
}

fn became(words: &Words, one: &Outcome) -> String {
    let label = words.say(match one.outcome {
        Handed::Moved => Text("Moved", "Déplacée"),
        Handed::Present => Text("Already there", "Déjà là"),
        Handed::Refused => Text("Refused", "Refusée"),
        Handed::Missing => Text("No longer here", "Plus ici"),
    });
    let said = one.message.clone().or_else(|| one.reason.map(|reason| words.say(why(reason)).into()));
    said.map_or_else(|| label.into(), |said| format!("{label}{} {said}", words.either(":".into(), "\u{a0}:".into())))
}

const fn why(reason: Reason) -> Text {
    match reason {
        Reason::SignedOut => Text("Not signed in", "Pas connecté"),
        Reason::Unreadable => Text("Login file unreadable", "Fichier de connexion illisible"),
        Reason::NoAddress => Text("No known API address", "Pas d'adresse d'API connue"),
        Reason::OtherApi => Text("Not an OpenAI-compatible API", "Pas une API compatible OpenAI"),
        Reason::OtherSignIn => Text("Douane cannot take this sign-in", "Douane ne peut pas reprendre cette connexion"),
        Reason::RouteTaken => Text("Route used by another endpoint", "Route prise par un autre point d'accès"),
    }
}

#[cfg(test)]
mod tests {
    use super::Moving;
    use crate::facts::{Fact, Facts, Mark};
    use api::{
        Problem,
        gateway::{Handed, Move, Outcome, Plan},
    };
    use serde_json::json;

    #[test]
    fn what_goes_is_what_can_and_was_not_kept() {
        let item = |id: &str, movable: bool| {
            json!({ "id": id, "accountId": "acc_00000000000000000000", "providerId": "claude", "kind": "login",
                "movable": movable, "reason": null })
        };
        let items = [item("one", true), item("two", true), item("three", true), item("four", false)];
        let plan: Plan =
            serde_json::from_value(json!({ "origin": null, "managementToken": false, "items": items })).unwrap();
        let mut moving = Moving::default();
        assert_eq!(moving.left(&plan), ["one", "two", "three"]);
        moving.stays.insert("two".into());
        moving.outcomes = vec![Outcome::of("one", Handed::Moved), Outcome::of("three", Handed::Refused)];
        // One that was refused can be tried again.
        assert_eq!(moving.left(&plan), ["three"]);
    }

    #[test]
    fn a_move_is_waited_for_until_it_is_refused() {
        let (mut facts, mark) = (Facts::default(), Mark::next());
        assert!(!Moving::default().is_away(&facts));
        let moving = Moving { sent: Some(mark), ..Moving::default() };
        assert!(moving.is_away(&facts));
        facts.keep(Fact::of::<Move>(Err(Problem { code: 1, message: "Busy".into(), data: None })).to(mark));
        assert!(!moving.is_away(&facts));
    }
}
