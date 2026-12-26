//! The gateway that answers for the accounts signed in here: on or off, what is left of its own accounts, and where
//! it is.

use super::{Hand, cards};
use crate::{
    app::Order,
    facts::Mark,
    form::{Field, Form},
    logo,
    pages::{accounts::USE, policy},
    sheet::Look,
    store::{Change, News, Store},
    texts::{OPEN_IT, REMOVE, SAVE, Text},
    theme::{Face, TEXT_META, TEXT_TITLE, Theme},
};
use api::{
    accounts::Quota,
    gateway::{Configure, ConfigureParams, PoolStatus, Quotas, SetEnabled, SetEnabledParams},
    settings::Settings,
};
use egui::{Sense, pos2, vec2};
use serde::{Deserialize, Serialize};

const USE_ABOUT: Text = Text(
    "When on, the accounts signed in on this machine are no longer used for Claude and Codex, nor for Grok and Antigravity behind Douane.",
    "Activé, les comptes connectés sur cette machine ne sont plus utilisés pour Claude et Codex, ni pour Grok et Antigravity derrière Douane.",
);
const LOCAL: Text = Text("Douane on this machine", "Douane sur cette machine");
const VIA: Text = Text("via {}", "via {}");
const FAILED: Text = Text("Could not read the {} limits", "Impossible de lire les limites de {}");
const EMPTY: Text = Text("{} reports no limits yet.", "{} ne signale encore aucune limite.");
const CONFIGURE: Text = Text("Configure proxy", "Configurer le proxy");
const HEADING: Text = Text("Subscription proxy", "Proxy d'abonnements");
const ABOUT: Text = Text(
    "Claude and Codex use this machine's gateway, Grok and Antigravity do too behind Douane, and OpenCode 2 adds its other models to its own. Other agents keep their own configuration.",
    "Claude et Codex utilisent la passerelle de cette machine, Grok et Antigravity aussi derrière Douane, et OpenCode 2 ajoute ses autres modèles aux siens. Les autres agents gardent leur configuration.",
);
const ENABLE: Text = Text("Use a subscription proxy", "Utiliser un proxy d'abonnements");
const BASE: Text = Text("API URL", "URL de l'API");
const DASHBOARD: Text = Text("Limits dashboard URL", "URL du tableau de bord des limites");
const KEY: Text = Text("API key (optional)", "Clé API (facultative)");
const KEY_ABOUT: Text = Text(
    "Leave empty to keep the saved key. This is the proxy's API key, not its dashboard management key.",
    "Laissez vide pour garder la clé enregistrée. Utilisez la clé API du proxy, pas sa clé de gestion du tableau de bord.",
);
const FORGET: Text = Text("Remove saved key", "Retirer la clé enregistrée");
const BAD: Text = Text(
    "Enter a full address starting with http:// or https://.",
    "Saisissez une adresse complète qui commence par http:// ou https://.",
);
const DOUANE: &str = "douane";
const CLI: &str = "cliproxyapi";

/// The gateway of the settings, whose addresses may still be nonsense.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub enabled: bool,
    kind: String,
    base_url: String,
    dashboard_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
}

impl Setup {
    pub fn is_douane(&self) -> bool {
        self.kind == DOUANE
    }

    pub fn name(&self) -> &'static str {
        if self.is_douane() { "Douane" } else { "CLIProxyAPI" }
    }

    fn first(kind: &str) -> Self {
        let base = if kind == DOUANE { "http://127.0.0.1:8787" } else { "http://127.0.0.1:8317" };
        let dashboard_url = dashboard(base, kind);
        Self { enabled: false, kind: kind.into(), base_url: base.into(), dashboard_url, mode: None }
    }

    /// The same behind another kind of gateway. What a person wrote stays, and what came with the first kind goes.
    fn of(&self, kind: &str) -> Self {
        let is_first = self.base_url == Self::first(&self.kind).base_url;
        let base_url = if is_first { Self::first(kind).base_url } else { self.base_url.clone() };
        let next = Self { kind: kind.into(), ..self.clone() };
        next.at(base_url)
    }

    fn at(&self, base_url: String) -> Self {
        let follows = self.dashboard_url.is_empty()
            || [DOUANE, CLI].iter().any(|kind| self.dashboard_url == dashboard(&self.base_url, kind));
        let dashboard_url = if follows { dashboard(&base_url, &self.kind) } else { self.dashboard_url.clone() };
        Self { base_url, dashboard_url, ..self.clone() }
    }

    fn is_sound(&self) -> bool {
        serde_json::to_value(self)
            .is_ok_and(|all| serde_json::from_value::<api::settings::SubscriptionProxy>(all).is_ok())
    }
}

/// The page of the limits that a gateway serves beside its API.
fn dashboard(base: &str, kind: &str) -> String {
    let base = base.trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    format!("{base}{}", if kind == DOUANE { "/admin/#quotas" } else { "/management.html#/quota" })
}

/// The one that is set up, whether it is on or not.
pub fn setup(store: &Store) -> Option<Setup> {
    let setup = serde_json::from_value::<Setup>(store.settings.get("subscriptionProxy")?.clone()).ok()?;
    (!setup.base_url.is_empty()).then_some(setup)
}

/// Asks it once more for what is left of its accounts.
pub fn look() -> Order {
    Order::learn::<Quotas>(api::Refresh { refresh: true })
}

fn kept(settings: Settings) -> News {
    News::Store(Change::Settings(Box::new(settings)))
}

/// Has the agents go through it, or not.
pub fn switch(form: &mut Form) {
    let Some(now) = setup(form.view.store) else { return };
    let (words, name) = (form.view.set.words, now.name());
    form.card("", |form| {
        let origin = now.base_url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        let origin = if now.mode.as_deref() == Some("local") { words.say(LOCAL).into() } else { origin };
        let called = words.fill(USE, name);
        form.about(words.say(USE_ABOUT));
        // One that is on can always be turned off.
        let held = policy::gate(&form.view, &now.base_url).filter(|_| !now.enabled);
        form.lock(held);
        let rect = form.told(&called, "", &origin, 180.0);
        let middle = rect.center().y;
        if crate::form::switch(form.ui, form.view.set, pos2(rect.right() - 24.0, middle), &called, now.enabled) {
            let params = SetEnabledParams { enabled: !now.enabled };
            form.orders.push(Order::ask::<SetEnabled>(params, kept));
        }
        let open = form.end(&mut (rect.right() - 60.0), middle, (None, &words.fill(OPEN_IT, name)), Look::Bare);
        if open.clicked() {
            form.orders.push(Order::Visit(now.dashboard_url.clone()));
        }
    });
}

/// What is left of its accounts, by provider.
pub fn pools(form: &mut Form, hand: &mut Hand, pooled: &[&Quota]) {
    let Some(now) = setup(form.view.store).filter(|now| now.enabled) else { return };
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let told = form.view.store.facts.of::<Quotas>();
    let problem = match told {
        Some(Err(problem)) => Some(problem),
        Some(Ok(pools)) if pools.status == PoolStatus::Unavailable => pools.error.as_deref().or(Some("")),
        _ => None,
    };
    if let Some(problem) = problem {
        let failed = words.fill(FAILED, now.name());
        let said = if problem.is_empty() {
            failed
        } else {
            format!("{failed}{} {}", words.either(":".into(), "\u{a0}:".into()), words.kept(problem))
        };
        form.card("", |form| form.note(&said, theme.danger));
    } else if pooled.is_empty() && matches!(told, Some(Ok(pools)) if pools.status == PoolStatus::Ready) {
        form.card("", |form| form.note(&words.fill(EMPTY, now.name()), theme.muted));
    }
    let mut done: Vec<&str> = Vec::new();
    for quota in pooled {
        if done.contains(&&*quota.provider_id) {
            continue;
        }
        done.push(&quota.provider_id);
        let of_it: Vec<_> = pooled.iter().filter(|one| one.provider_id == quota.provider_id).copied().collect();
        let rect = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 36.0), Sense::hover()).0;
        let middle = rect.center().y;
        let mark = pos2(rect.left() + 11.0, middle);
        logo::show(form.ui, set, &quota.provider_id, &quota.provider_name, mark, 18.0);
        let title = Theme::text(Face::Title, TEXT_TITLE, theme.foreground);
        let title = set.line(&quota.provider_name, title, rect.width() - 200.0);
        let via = set.line(words.fill(VIA, now.name()), Theme::text(Face::Text, TEXT_META, theme.muted), 180.0);
        let after = rect.left() + 30.0 + title.size().x + 8.0;
        form.read(pos2(rect.left() + 30.0, middle - title.size().y / 2.0), title, theme.foreground);
        form.read(pos2(after, middle - via.size().y / 2.0), via, theme.muted);
        cards::show(form, hand, &of_it, false);
        form.ui.add_space(8.0);
    }
}

/// Where it is and what it takes to speak to it. Each answer is kept as soon as it is given.
pub fn configure(form: &mut Form) {
    let words = form.view.set.words;
    let now = setup(form.view.store).unwrap_or_else(|| Setup::first(DOUANE));
    form.explain([("", words.say(ABOUT))]);
    form.card(words.say(HEADING), |form| {
        if !form.unfold(words.say(CONFIGURE)) {
            return;
        }
        let mut next = now.clone();
        let held = policy::gate(&form.view, &now.base_url).filter(|_| !now.enabled);
        form.part("on", true, |form| {
            form.about(words.say(USE_ABOUT));
            form.lock(held);
            if form.switch(words.say(ENABLE), "", now.enabled) {
                next.enabled = !now.enabled;
            }
        });
        if now.mode.as_deref() == Some("local") {
            form.note(words.say(LOCAL), form.view.set.theme.muted);
        } else {
            let kinds = [(DOUANE, "Douane".to_string()), (CLI, "CLIProxyAPI".to_string())];
            let kind = if now.is_douane() { DOUANE } else { CLI };
            if let Some(kind) = form.pick(words.say(HEADING), "", &kinds, kind) {
                next = now.of(kind);
            }
            let field = || Field { wide: 380.0, hint: "http://", ..Field::default() };
            if let Some(base) = form.field(words.say(BASE), "", &now.base_url, field()) {
                next = now.at(base.trim().into());
            }
            if let Some(url) = form.field(words.say(DASHBOARD), "", &now.dashboard_url, field()) {
                next.dashboard_url = url.trim().into();
            }
        }
        if next != now {
            if next.is_sound() { save(form, &next, None) } else { form.orders.push(Order::Say(BAD)) }
        }
        key(form, &now);
    });
}

fn key(form: &mut Form, now: &Setup) {
    let words = form.view.set.words;
    form.about(words.say(KEY_ABOUT));
    let field = Field { wide: 380.0, secret: true, ..Field::default() };
    if let Some(key) = form.sends(words.say(KEY), "", "", field, words.say(SAVE)) {
        save(form, now, Some(Some(key)));
    }
    if form.sure(words.say(FORGET), words.say(REMOVE)) {
        save(form, now, Some(None));
    }
}

fn save(form: &mut Form, setup: &Setup, key: Option<Option<String>>) {
    let proxy = serde_json::to_value(setup).and_then(serde_json::from_value);
    if let Ok(subscription_proxy) = proxy {
        let mark = if matches!(key, Some(Some(_))) { form.entrust(form.view.set.words.say(KEY)) } else { Mark::next() };
        form.orders.push(Order::hands::<Configure>(mark, ConfigureParams { subscription_proxy, key }, kept));
    }
}

#[cfg(test)]
mod tests {
    use super::{CLI, DOUANE, Setup};

    #[test]
    fn the_dashboard_follows_the_gateway_until_a_person_writes_one() {
        let first = Setup::first(DOUANE).of(CLI);
        assert_eq!(first.base_url, "http://127.0.0.1:8317");
        assert_eq!(first.dashboard_url, "http://127.0.0.1:8317/management.html#/quota");
        let moved = first.at("https://gate.example/v1".into());
        assert_eq!(moved.dashboard_url, "https://gate.example/management.html#/quota");
        let own = Setup { dashboard_url: "https://see.example/".into(), ..moved };
        assert_eq!(own.of(DOUANE).dashboard_url, "https://see.example/");
        assert_eq!(own.of(DOUANE).base_url, "https://gate.example/v1");
        assert!(own.is_sound() && !own.at("nowhere".into()).is_sound());
    }
}
