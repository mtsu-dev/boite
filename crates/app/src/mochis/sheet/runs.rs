//! What a mochi runs on: its model, its effort and what it may do by itself, the models and the accounts it may use, and
//! what it may spend in a day.

use super::Here;
use crate::{
    app::Order,
    choices,
    form::{Field, Form, button_wide},
    models::Picker,
    sheet::{Look, press},
    texts::{MODEL, PAUSED, TAKE_OUT, Text},
    theme::{Face, TEXT_BODY, Theme},
};
use api::{
    AccountId, MochiId,
    composer::Choice,
    mochis::{
        Config, Configure, ConfigureParams, GetConfig, Grant, GrantsParams, Selection, SetGrants, Snapshot, Standing,
    },
    team::{Config as Helpers, Profile as Route},
};
use egui::{Rect, pos2, vec2};

const ALLOWED: Text = Text("Allowed models for this mochi", "Modèles autorisés pour ce mochi");
const ALLOWED_HINT: Text = Text(
    "Its model must be allowed. Removing access stops the work that uses it and pauses it for review.",
    "Son modèle doit être autorisé. Retirer un accès arrête les travaux qui s'en servent et les suspend pour vérification.",
);
const ADD: Text = Text("Add model", "Ajouter un modèle");
const ITS_MODEL: Text = Text("Its model", "Son modèle");
const HELPERS_MODELS: Text = Text("Subagent models", "Modèles des sous-agents");
const HELPERS: Text = Text("Allow subagents", "Autoriser les sous-agents");
const ACCOUNTS: Text = Text("Account access", "Accès aux comptes");
const ACCOUNTS_HINT: Text = Text(
    "Which accounts it may use, subagents included. Removing access stops the executions that use it.",
    "Quels comptes il peut utiliser, sous-agents compris. Retirer un accès arrête les exécutions qui s'en servent.",
);
const EVERY_ACCOUNT_HINT: Text = Text(
    "Which mochis may use each account, subagents included. Removing access stops the executions that use it.",
    "Quels mochis peuvent utiliser chaque compte, sous-agents compris. Retirer un accès arrête les exécutions qui s'en servent.",
);
const EVERY_MOCHI: Text = Text("All mochis, including future mochis", "Tous les mochis, actuels et futurs");
pub const ENGINE: Text = Text("Background work", "Travail en arrière-plan");
const PROJECTS: Text = Text("Add projects", "Ajouter des projets");
const PROJECTS_HINT: Text = Text(
    "The mochi can register a folder of this machine as a project when you allow it.",
    "Le mochi peut enregistrer un dossier de cette machine comme projet si vous l'autorisez.",
);
const MEMORY: Text = Text("Update memory after each answer", "Mettre à jour la mémoire après chaque réponse");
const MEMORY_HINT: Text = Text(
    "A small helper rewrites its memory from what you asked and what it answered.",
    "Un petit assistant réécrit sa mémoire à partir de ce que vous avez demandé et de ce qu'il a répondu.",
);
const NIGHTS: Text = Text("Tidy its files at night", "Ranger ses fichiers la nuit");
const NIGHTS_HINT: Text = Text(
    "Each night it reads the day again and tidies its memory and its notebooks. A night can be undone in its brain.",
    "Chaque nuit, il relit sa journée et range sa mémoire et ses carnets. Une nuit s'annule dans son cerveau.",
);
const BUDGET: Text = Text("Daily budget for its own wakes, in dollars", "Budget quotidien de ses réveils, en dollars");
const BUDGET_HINT: Text = Text(
    "Past it, its routines and events wait until tomorrow. Your messages always run.",
    "Au-delà, ses routines et ses événements attendent le lendemain. Vos messages passent toujours.",
);
const NO_CAP: Text = Text("No cap", "Sans limite");

pub fn choice(own: &Selection) -> Choice {
    Choice {
        provider_id: own.provider_id.clone(),
        account_id: own.account_id,
        permission_mode: own.permission_mode,
        model: own.model.clone(),
        effort: own.effort.clone(),
        speed: None,
    }
}

pub fn selection(choice: &Choice) -> Selection {
    Selection {
        provider_id: choice.provider_id.clone(),
        account_id: choice.account_id,
        model: choice.model.clone(),
        effort: choice.effort.clone(),
        permission_mode: choice.permission_mode,
    }
}

/// What a person chose, taken out of what is to be done: here it is not for the conversation in view.
fn chosen(form: &mut Form, asked: Vec<Order>) -> Option<Choice> {
    let mut chosen = None;
    for order in asked {
        match order {
            Order::Choose(choice) => chosen = Some(choice),
            other => form.orders.push(other),
        }
    }
    chosen
}

/// The three controls of the row under the box, in a line.
pub fn pick(form: &mut Form, picker: &mut Picker, about: &str, now: &Choice) -> Option<Choice> {
    const WIDE: f32 = 520.0;
    let view = form.view;
    let room = WIDE.min(form.ui.available_width() - 160.0);
    let rect = form.line(view.set.words.say(MODEL), about, room);
    let mut asked = Vec::new();
    choices::show(form.ui, &view, now, picker, (rect.left_center(), (room, room)), &mut asked);
    chosen(form, asked)
}

fn configure(here: &Here, config: Config) -> Order {
    let (agent_id, expected_revision) = (here.profile.id, here.profile.revision);
    Order::tell::<Configure>(ConfigureParams { agent_id, expected_revision, config })
}

pub fn show(form: &mut Form, here: &Here, [picker, more, helpers]: &mut [Picker; 3]) {
    let words = form.view.set.words;
    let danger = form.view.set.theme.danger;
    let config = match form.view.store.facts.of::<GetConfig>() {
        None => return form.card(words.say(MODEL), |form| form.wait()),
        Some(Err(problem)) => {
            return form.card(words.say(MODEL), |form| form.note(problem, danger));
        }
        Some(Ok(config)) => config,
    };
    form.card(words.say(MODEL), |form| {
        if let Some(chosen) = pick(form, picker, "", &choice(&config.default_route)) {
            let mut config = config.clone();
            config.default_route = selection(&chosen);
            allow(form, &mut config.allowed_routes, &chosen);
            form.orders.push(configure(here, config));
        }
    });
    // Both lists can have the same model.
    form.card(words.say(ALLOWED), |form| form.part("allowed", true, |form| allowed(form, here, config, more)));
    form.card(words.say(HELPERS_MODELS), |form| form.part("helped", true, |form| helped(form, here, config, helpers)));
    accounts(form, here);
    form.card(words.say(ENGINE), |form| limits(form, here, config));
}

/// The agent that runs a model: two of them can have one of the same name.
fn agent(form: &Form, route: &Route) -> String {
    let store = form.view.store;
    let account = store.accounts.iter().find(|account| account.id == route.account_id);
    account.map(|account| store.agent(&account.provider_id).to_string()).unwrap_or_default()
}

/// The models it may take beside its own.
fn allowed(form: &mut Form, here: &Here, config: &Config, more: &mut Picker) {
    let words = form.view.set.words;
    form.note(words.say(ALLOWED_HINT), form.view.set.theme.muted);
    for (nth, route) in config.allowed_routes.iter().enumerate() {
        let own = &config.default_route;
        let is_own = route.account_id == own.account_id && Some(&route.model) == own.model.as_ref();
        form.part((route.account_id, &route.model), true, |form| {
            if is_own {
                // An account that is gone has no agent.
                let agent = agent(form, route);
                let said = [&*agent, words.say(ITS_MODEL)].into_iter().filter(|said| !said.is_empty());
                form.told(&route.name, "", &said.collect::<Vec<_>>().join(" \u{b7} "), 0.0);
            } else if form.does(&route.name, &agent(form, route), words.say(TAKE_OUT)) {
                let mut config = config.clone();
                config.allowed_routes.remove(nth);
                form.orders.push(configure(here, config));
            }
        });
    }
    if let Some(added) = add(form, more, &choice(&config.default_route)) {
        let mut config = config.clone();
        allow(form, &mut config.allowed_routes, &added);
        form.orders.push(configure(here, config));
    }
}

/// Whether it may have others work for it, and on what.
fn helped(form: &mut Form, here: &Here, config: &Config, more: &mut Picker) {
    let (words, own) = (form.view.set.words, &config.subagents);
    let put = |subagents| configure(here, Config { subagents, ..config.clone() });
    if form.switch(words.say(HELPERS), "", own.enabled) {
        form.orders.push(put(Helpers { enabled: !own.enabled, ..own.clone() }));
    }
    if !own.enabled {
        return;
    }
    if form.switch(words.say(PAUSED), "", own.paused) {
        form.orders.push(put(Helpers { paused: !own.paused, ..own.clone() }));
    }
    for (nth, route) in own.profiles.iter().enumerate() {
        form.part((route.account_id, &route.model), true, |form| {
            if form.does(&route.name, &agent(form, route), words.say(TAKE_OUT)) {
                let mut subagents = own.clone();
                subagents.profiles.remove(nth);
                form.orders.push(put(subagents));
            }
        });
    }
    if let Some(added) = add(form, more, &choice(&config.default_route)) {
        let mut subagents = own.clone();
        allow(form, &mut subagents.profiles, &added);
        form.orders.push(put(subagents));
    }
}

/// Has the settings list a model, which it may not run on otherwise.
fn allow(form: &Form, routes: &mut Vec<Route>, choice: &Choice) {
    let known = choices::model(form.view.store, choice);
    let Some(model) = choice.model.clone().or_else(|| known.map(|model| model.id.clone())) else {
        return;
    };
    let is_same = |route: &Route| route.account_id == choice.account_id && route.model == model;
    if routes.iter().any(is_same) {
        return;
    }
    routes.push(Route {
        id: format!("{}-{}", choice.account_id, model),
        name: known.map_or(&model, |known| &known.name).clone(),
        provider_id: choice.provider_id.clone(),
        account_id: choice.account_id,
        model,
        effort: None,
    });
}

/// The button that opens the list of models, for one more.
fn add(form: &mut Form, picker: &mut Picker, now: &Choice) -> Option<Choice> {
    let (view, set) = (form.view, form.view.set);
    let name = set.words.say(ADD);
    let wide = button_wide(set, name);
    let rect = form.line("", "", wide);
    let place = Rect::from_center_size(pos2(rect.right() - wide / 2.0, rect.center().y), vec2(wide, 36.0));
    let pressed = press(form.ui, form.ui.scope_id().with("add model"), place, name, Look::Outline, set.theme);
    let said = set.line(name, Theme::text(Face::Medium, TEXT_BODY, set.theme.foreground), wide);
    form.ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.foreground);
    let mut asked = Vec::new();
    picker.under(form.ui, &view, &pressed, now, &mut asked);
    chosen(form, asked)
}

/// Which accounts it may use. One that no list names is for every mochi.
fn accounts(form: &mut Form, here: &Here) {
    let (words, store, grants) = (form.view.set.words, form.view.store, &here.known.account_grants);
    form.card(words.say(ACCOUNTS), |form| {
        form.note(words.say(ACCOUNTS_HINT), form.view.set.theme.muted);
        for account in &store.accounts {
            let granted = grants.iter().find(|grant| grant.account_id == account.id);
            let granted = granted.and_then(|grant| grant.agent_ids.as_ref());
            let has = granted.is_none_or(|ids| ids.contains(&here.profile.id));
            let name = format!("{}, {}", store.agent(&account.provider_id), words.account(&account.label));
            if form.switch(&name, "", has) {
                let all = || here.known.profiles.iter().map(|profile| profile.id).collect::<Vec<MochiId>>();
                let mut ids = granted.cloned().unwrap_or_else(all);
                ids.retain(|id| *id != here.profile.id);
                if !has {
                    ids.push(here.profile.id);
                }
                form.orders.push(grant(here.known, account.id, Some(ids)));
            }
        }
    });
}

/// Which mochis may use each account, those to come among them.
pub fn every_account(form: &mut Form, known: &Snapshot) {
    let (words, store) = (form.view.set.words, form.view.store);
    let mochis = || known.profiles.iter().filter(|profile| profile.own.status != Standing::Archived);
    form.card(words.say(ACCOUNTS), |form| {
        form.note(words.say(EVERY_ACCOUNT_HINT), form.view.set.theme.muted);
        for account in &store.accounts {
            let granted = known.account_grants.iter().find(|grant| grant.account_id == account.id);
            let granted = granted.and_then(|grant| grant.agent_ids.as_ref());
            let name = format!("{}, {}", store.agent(&account.provider_id), words.account(&account.label));
            if form.switch(&name, words.say(EVERY_MOCHI), granted.is_none()) {
                let some = granted.is_none().then(|| mochis().map(|profile| profile.id).collect());
                form.orders.push(grant(known, account.id, some));
            }
            let Some(ids) = granted else { continue };
            form.part(("mochis of", account.id), true, |form| {
                form.inset(|form| {
                    for profile in mochis() {
                        let has = ids.contains(&profile.id);
                        if form.pill(&profile.own.name, has).clicked() {
                            let mut ids = ids.clone();
                            ids.retain(|id| *id != profile.id);
                            ids.extend((!has).then_some(profile.id));
                            form.orders.push(grant(known, account.id, Some(ids)));
                        }
                    }
                });
            });
        }
    });
}

/// The same grants with another one for this account.
fn grant(known: &Snapshot, account_id: AccountId, agent_ids: Option<Vec<MochiId>>) -> Order {
    let mut grants = known.account_grants.clone();
    grants.retain(|grant| grant.account_id != account_id);
    grants.push(Grant { account_id, agent_ids });
    Order::tell::<SetGrants>(GrantsParams { grants })
}

/// What it may do by itself, and spend.
fn limits(form: &mut Form, here: &Here, config: &Config) {
    let words = form.view.set.words;
    let mut changed = None;
    let on = [config.add_projects == Some(true), config.auto_memory != Some(false), config.nightly_tidy != Some(false)];
    let may = here.profile.builtin.is_none();
    if may && form.switch(words.say(PROJECTS), words.say(PROJECTS_HINT), on[0]) {
        changed = Some(Config { add_projects: Some(!on[0]), ..config.clone() });
    }
    if form.switch(words.say(MEMORY), words.say(MEMORY_HINT), on[1]) {
        changed = Some(Config { auto_memory: Some(!on[1]), ..config.clone() });
    }
    if form.switch(words.say(NIGHTS), words.say(NIGHTS_HINT), on[2]) {
        changed = Some(Config { nightly_tidy: Some(!on[2]), ..config.clone() });
    }
    let now = config.daily_budget_usd.map(|budget| budget.to_string()).unwrap_or_default();
    let look = Field { wide: 120.0, hint: words.say(NO_CAP), ..Field::default() };
    if let Some(budget) = form.field(words.say(BUDGET), words.say(BUDGET_HINT), &now, look) {
        let budget = budget.trim().trim_start_matches('$').replace(',', ".");
        if let (Ok(_), _) | (_, true) = (budget.parse::<f64>(), budget.is_empty()) {
            changed = Some(Config { daily_budget_usd: budget.parse().ok(), ..config.clone() });
        }
    }
    form.orders.extend(changed.map(|config| configure(here, config)));
}
