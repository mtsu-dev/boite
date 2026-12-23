//! The agents: their accounts and how each signs in, those that can be installed, and those that are turned off.

use crate::{
    app::Order,
    form::{Field, Form},
    popover::meter,
    sheet::Look,
    store::{News, Store},
    texts::Text,
    updates::FAILED,
};
use api::{
    accounts::{
        self, Account, AccountStatus, Add, AddParams, CheckParams, InputParams, Login, LoginState, Named, RenameParams,
    },
    installs::{self, InstallState, UpdateState},
    providers::{self, Provider},
};
use egui::{Rect, vec2};
use serde_json::Value;

const MINE: Text = Text("My accounts", "Mes comptes");
const MORE: Text = Text("Add an agent", "Ajouter un agent");
const OFF: Text = Text("Turned off", "Désactivés");
const USE: Text = Text("Use {}", "Utiliser {}");
const TURN_ON: Text = Text("Turn on", "Activer");
const INSTALL: Text = Text("Install", "Installer");
const ABSENT: Text = Text("Not installed", "Pas installé");
const VERIFYING: Text = Text("Checking the download", "Vérification de l'archive");
const EXTRACTING: Text = Text("Unpacking", "Décompression");
const GUIDE: Text = Text(
    "Not installed. It comes with its own installer: run it, and Boite finds it on its own.",
    "Pas installé. Il vient avec son propre installateur\u{a0}: lancez-le, et Boite le trouve tout seul.",
);
const NAME: Text = Text("Account name", "Nom du compte");
const CHECK: Text = Text("Check connection", "Vérifier la connexion");
const SIGN_IN: Text = Text("Sign in", "Se connecter");
const AGAIN: Text = Text("Sign in again", "Se reconnecter");
const REMOVE: Text = Text("Remove", "Supprimer");
const ANOTHER: Text = Text("Add another account", "Ajouter un autre compte");
const EARLIER: Text = Text("Show its limits first", "Afficher ses limites en premier");
const FIRST: Text = Text("Move to the top", "Mettre en tête");
const UPDATE: Text = Text("Update", "Mettre à jour");
const LATEST: Text = Text("Version {} is available", "Version {} disponible");
const UNINSTALL: Text = Text("Uninstall", "Désinstaller");
const RELEASE: Text = Text("Installed by Boite", "Installé par Boite");
const STARTING: Text = Text("Starting the sign-in", "Démarrage de la connexion");
const PAGE: Text = Text("Open the sign-in page", "Ouvrir la page de connexion");
const FINISH: Text = Text(
    "Finish in your browser. This turns ready on its own.",
    "Terminez dans votre navigateur. La connexion passera prête toute seule.",
);
const CODE: Text = Text("Code or address the page ends on", "Code ou adresse sur laquelle la page se termine");
const PASTE: Text = Text("Paste it here", "Collez-le ici");
const CANCEL: Text = Text("Cancel", "Annuler");
const COUNT: Text = Text("{} accounts", "{} comptes");
const FREE: Text = Text("Ready on its free models", "Prêt avec ses modèles gratuits");

const fn status(status: AccountStatus) -> Text {
    match status {
        AccountStatus::Unknown => Text("Not checked yet", "Pas encore vérifié"),
        AccountStatus::Ok => Text("Ready", "Prêt"),
        AccountStatus::Unauthenticated => Text("Not signed in", "Non connecté"),
        AccountStatus::Error => Text("Error", "Erreur"),
    }
}

fn own<'a>(store: &'a Store, agent: &Provider) -> Vec<&'a Account> {
    store.accounts.iter().filter(|account| account.provider_id == agent.id).collect()
}

pub fn show(form: &mut Form) {
    let words = form.view.set.words;
    let agents = &form.view.store.providers;
    let (on, off): (Vec<_>, Vec<_>) = agents.iter().partition(|agent| agent.enabled);
    let (here, absent): (Vec<_>, Vec<_>) = on.into_iter().partition(|agent| agent.available);
    form.card(words.say(MINE), |form| here.iter().for_each(|agent| known(form, agent)));
    if !absent.is_empty() {
        form.card(words.say(MORE), |form| absent.iter().for_each(|agent| missing(form, agent)));
    }
    if !off.is_empty() {
        form.card(words.say(OFF), |form| {
            for agent in off {
                if form.button(&agent.name, "", words.say(TURN_ON), Look::Outline) {
                    form.orders.push(turn(agent, true));
                }
            }
        });
    }
}

fn turn(agent: &Provider, enabled: bool) -> Order {
    Order::tell::<providers::SetEnabled>(providers::SetEnabledParams { provider_id: agent.id.clone(), enabled })
}

/// An agent that can run, and all that a person can do with it once its line is open.
fn known(form: &mut Form, agent: &Provider) {
    let (words, store) = (form.view.set.words, form.view.store);
    let accounts = own(store, agent);
    let updates = store.facts.known::<installs::Updates>();
    let newer = updates.and_then(|all| all.iter().find(|update| update.provider_id == agent.id && update.pending));
    let under = match (newer.and_then(|newer| newer.latest.as_ref()), &*accounts) {
        (Some(version), _) => words.fill(LATEST, version),
        (None, _) if agent.sign_in_optional == Some(true) => words.say(FREE).into(),
        (None, []) => words.say(status(AccountStatus::Unauthenticated)).into(),
        (None, [one]) => format!("{} · {}", words.account(&one.label), words.say(status(one.status))),
        (None, all) => words.fill(COUNT, all.len()),
    };
    if !form.fold(&agent.id, &agent.name, &under) {
        return;
    }
    if let Some(newer) = newer
        && form.button(&under, "", words.say(UPDATE), Look::Primary)
        && newer.state != UpdateState::Updating
    {
        form.orders.push(Order::tell::<installs::Update>(installs::Named { provider_id: agent.id.clone() }));
    }
    for account in &accounts {
        self::account(form, account);
    }
    if form.button(words.say(ANOTHER), "", words.say(SIGN_IN), Look::Outline) {
        let label = format!("{} {}", agent.short_name, accounts.len() + 1);
        let params = AddParams { provider_id: agent.id.clone(), label, use_default_location: false };
        form.orders.push(Order::ask::<Add>(params, News::Joined));
    }
    if form.switch(&words.fill(USE, &agent.name), "", true) {
        form.orders.push(turn(agent, false));
    }
    if let Some(InstallState::Installed { .. }) = agent.install
        && form.sure(words.say(RELEASE), words.say(UNINSTALL))
    {
        form.orders.push(Order::tell::<installs::Uninstall>(installs::Named { provider_id: agent.id.clone() }));
    }
}

fn account(form: &mut Form, account: &Account) {
    let (words, account_id) = (form.view.set.words, account.id);
    let login = form.view.store.logins.iter().find(|login| login.account_id == account_id);
    form.part(account_id, true, |form| {
        let said = [account.identity.as_deref(), Some(words.say(status(account.status)))];
        let said = said.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        if let Some(login) = login.filter(|login| login.state == LoginState::Running) {
            return signing(form, account, login);
        }
        let field = Field { hint: words.say(NAME), ..Field::default() };
        if let Some(label) = form.field(words.say(NAME), &said, words.account(&account.label), field) {
            form.orders.push(Order::tell::<accounts::Rename>(RenameParams { account_id, label }));
        }
        if let Some(failed) = login.filter(|login| login.state == LoginState::Failed) {
            form.note(failed.output.trim(), form.view.set.theme.danger);
        }
        if form.button(&said, "", words.say(CHECK), Look::Outline) {
            form.orders.push(Order::tell::<accounts::Check>(CheckParams { account_id, refresh: true }));
        }
        let (name, look) = match account.status {
            AccountStatus::Unauthenticated | AccountStatus::Error => (SIGN_IN, Look::Primary),
            AccountStatus::Ok | AccountStatus::Unknown => (AGAIN, Look::Outline),
        };
        if form.button(words.account(&account.label), "", words.say(name), look) {
            form.orders.push(Order::tell::<accounts::SignIn>(Named { account_id }));
        }
        if form.view.store.accounts.len() > 1 && form.button(words.say(EARLIER), "", words.say(FIRST), Look::Bare) {
            form.orders.push(Order::Set("quotaOrder", order(form.view.store, account)));
        }
        if form.sure(&words.fill(Text("Account {}", "Compte {}"), words.account(&account.label)), words.say(REMOVE)) {
            form.orders.push(Order::tell::<accounts::Remove>(Named { account_id }));
        }
    });
}

/// Every account, this one first.
fn order(store: &Store, first: &Account) -> Value {
    let mut all: Vec<_> = crate::limits::shown(store).iter().map(|quota| quota.account_id.clone()).collect();
    let first = first.id.to_string();
    all.retain(|id| *id != first);
    all.insert(0, first);
    all.into()
}

/// The sign-in of an account that runs: where it is done, and what it asks for.
fn signing(form: &mut Form, account: &Account, login: &Login) {
    let (words, account_id) = (form.view.set.words, account.id);
    let last = login.output.trim().lines().rev().take(3).collect::<Vec<_>>();
    let said = last.into_iter().rev().collect::<Vec<_>>().join("\n");
    form.note(if said.is_empty() { words.say(STARTING) } else { &said }, form.view.set.theme.muted);
    if let Some(url) = &login.url {
        if form.button(words.say(FINISH), "", words.say(PAGE), Look::Primary) {
            form.orders.push(Order::Visit(url.clone()));
        }
    } else {
        form.wait();
    }
    let field = Field { hint: words.say(PASTE), secret: true, ..Field::default() };
    if let Some(text) = form.field(words.say(CODE), "", "", field) {
        form.orders.push(Order::tell::<accounts::SignInInput>(InputParams { account_id, text }));
    }
    if form.button(words.account(&account.label), "", words.say(CANCEL), Look::Outline) {
        form.orders.push(Order::tell::<accounts::CancelSignIn>(Named { account_id }));
    }
}

/// An agent that is not on this machine: how to have it, or how far that is.
fn missing(form: &mut Form, agent: &Provider) {
    let (set, words) = (form.view.set, form.view.set.words);
    let provider_id = agent.id.clone();
    let (under, done, error) = match &agent.install {
        None => (words.say(GUIDE).into(), None, None),
        Some(InstallState::Absent { archive_bytes, .. }) => {
            (format!("{} · {}", words.say(ABSENT), words.weight(*archive_bytes)), None, None)
        }
        Some(InstallState::Downloading { received_bytes, total_bytes, .. }) => {
            let share = *received_bytes as f32 / (*total_bytes).max(1) as f32;
            (format!("{} / {}", words.weight(*received_bytes), words.weight(*total_bytes)), Some(share), None)
        }
        Some(InstallState::Verifying { .. }) => (words.say(VERIFYING).into(), Some(1.0), None),
        Some(InstallState::Extracting { .. }) => (words.say(EXTRACTING).into(), Some(1.0), None),
        Some(InstallState::Installed { version, .. }) => (version.clone(), None, None),
        Some(InstallState::Failed { message, .. }) => (words.say(FAILED).into(), None, Some(message)),
    };
    let rect = form.told(&agent.name, "", &under, 180.0);
    if let Some(share) = done {
        let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 7.0));
        meter(form.ui, set.theme, track, share, set.theme.accent, &format!("{}: {under}", agent.name));
    } else if agent.install.is_some() {
        let wide = crate::form::button_wide(set, words.say(INSTALL));
        let place = rect.with_min_x(rect.right() - wide);
        if crate::form::button(form.ui, set, place, (&agent.name, words.say(INSTALL)), Look::Outline) {
            form.orders.push(Order::tell::<installs::Install>(installs::Named { provider_id }));
        }
    }
    if let Some(error) = error {
        form.note(error, set.theme.danger);
    }
}
