//! What the line of an agent holds once it is open.

use super::{
    Hand, account, methods,
    row::{self, USE},
    setup::{self, Step},
};
use crate::{
    app::Order,
    form::Form,
    popover::meter,
    sheet::Look,
    texts::{CANCEL, Text},
    theme::{Face, Theme, icon},
};
use api::{
    installs::{self, InstallState, UpdateState},
    providers::{self, Provider, SignsIn},
};
use egui::{Rect, Vec2, pos2};

const MINE: Text = Text("My accounts", "Mes comptes");
const FOR_MORE: Text = Text("Sign in for more models", "Se connecter pour plus de modèles");
const ANOTHER: Text = Text("Add another account", "Ajouter un autre compte");
const CHOOSE: Text = Text("Choose an account in each conversation.", "Choisissez le compte dans chaque conversation.");
const ADVANCED: Text = Text("Advanced settings", "Réglages avancés");
const UPDATE: Text = Text("Update", "Mettre à jour");
const LATEST: Text = Text("Version {} is available", "Version {} disponible");
const SKIP: Text = Text("Skip", "Ignorer");
const SKIPPED: Text = Text("{} skipped", "{} ignorée");
const AGAIN: Text = Text("Offer it again", "Proposer à nouveau");
const UNINSTALL: Text = Text("Uninstall", "Désinstaller");
const COPY_OF_BOITE: Text = Text("Boite's copy", "Copie de Boite");
const RUNS_FROM: Text = Text("Runs from", "Lancé depuis");
const ADDED: Text = Text("Added on this machine", "Ajouté sur cette machine");
const REMOVE: Text = Text("Remove the provider", "Supprimer le fournisseur");

/// What the line of an agent holds: how to have it, its accounts, and what few people change.
pub fn show(form: &mut Form, hand: &mut Hand, agent: &Provider) {
    let (words, theme, store) = (form.view.set.words, form.view.set.theme, form.view.store);
    let step = Step::of(store, hand, agent);
    let gateway = setup::through(store, agent);
    let adds = agent.enabled && step == Step::Ready && hand.adds.as_ref() == Some(&agent.id);
    match step {
        _ if !agent.enabled => {}
        Step::Installing => progress(form, hand, agent),
        Step::Gateway | Step::SigningIn => {}
        Step::Ready if !adds => {}
        Step::SignIn | Step::External if gateway.is_some() => {}
        _ if adds => methods::show(form, hand, agent, if agent.available { Step::SignIn } else { Step::Install }),
        _ => methods::show(form, hand, agent, step),
    }
    if let Some(InstallState::Failed { message, .. }) = &agent.install {
        form.remark(&words.kept(message), theme.danger);
    }
    let accounts: Vec<_> = setup::own(store, agent).collect();
    let can_add = agent.enabled && gateway.is_none() && step == Step::Ready;
    if let Some((name, origin)) = &gateway {
        form.fact(name, origin);
    } else if !accounts.is_empty() || can_add {
        heading(form, hand, agent, (can_add, adds));
        for account in &accounts {
            account::show(form, hand, agent, account);
        }
        if can_add && accounts.len() > 1 {
            form.remark(words.say(CHOOSE), theme.muted);
        }
    }
    form.part("advanced", true, |form| {
        if form.unfold(words.say(ADVANCED)) {
            advanced(form, agent);
        }
    });
}

fn heading(form: &mut Form, hand: &mut Hand, agent: &Provider, (can_add, adds): (bool, bool)) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let rect = form.more(48.0);
    let title = set.line(words.say(MINE), Theme::text(Face::Title, 16.0, theme.foreground), 300.0);
    form.read(pos2(rect.left(), rect.center().y - title.size().y / 2.0), title, theme.foreground);
    let (mut right, middle) = (rect.right(), rect.center().y);
    if adds {
        if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
            hand.adds = None;
        }
        return;
    }
    if !can_add {
        return;
    }
    let (can_link, signs_in) = (methods::can_link(form, agent), agent.login != SignsIn::default());
    if setup::is_free(form.view.store, agent) && signs_in {
        if form.end(&mut right, middle, (None, words.say(FOR_MORE)), Look::Primary).clicked() {
            form.orders.extend(methods::sign_in(form, hand, agent, false));
        }
    } else if (signs_in || agent.id == "antigravity")
        && form.end(&mut right, middle, (Some(icon::PLUS), words.say(ANOTHER)), Look::Outline).clicked()
    {
        if can_link || !signs_in {
            hand.adds = Some(agent.id.clone());
        } else {
            form.orders.extend(methods::sign_in(form, hand, agent, true));
        }
    }
    if can_link
        && !signs_in
        && agent.id != "antigravity"
        && form.end(&mut right, middle, (Some(icon::TERMINAL), words.say(methods::USE_CLI)), Look::Outline).clicked()
    {
        form.orders.push(methods::link(form, agent));
    }
}

/// How far the download is, and the way to stop it.
fn progress(form: &mut Form, hand: &mut Hand, agent: &Provider) {
    let (set, words) = (form.view.set, form.view.set.words);
    let rect = form.more(48.0);
    let mut right = rect.right();
    if let Some(
        InstallState::Downloading { operation_id, .. }
        | InstallState::Verifying { operation_id, .. }
        | InstallState::Extracting { operation_id, .. },
    ) = &agent.install
        && form.end(&mut right, rect.center().y, (None, words.say(CANCEL)), Look::Bare).clicked()
    {
        let params = installs::CancelParams { provider_id: agent.id.clone(), operation_id: operation_id.clone() };
        form.orders.push(Order::tell::<installs::Cancel>(params));
        hand.chained.remove(&agent.id);
    }
    let share = match &agent.install {
        Some(InstallState::Downloading { received_bytes, total_bytes, .. }) => {
            *received_bytes as f32 / (*total_bytes).max(1) as f32
        }
        _ => 1.0,
    };
    let track = Rect::from_center_size(rect.center(), Vec2::new(0.0, 7.0));
    let track = track.with_min_x(rect.left()).with_max_x(right - 8.0);
    let said = format!("{}: {}", agent.name, row::state(form, agent, Step::Installing));
    meter(form.ui, set.theme, track, share, set.theme.accent, &said);
}

/// A version that came out: to take it, to say no to it, and to take the no back.
fn newer(form: &mut Form, agent: &Provider) {
    let words = form.view.set.words;
    let updates = form.view.store.facts.known::<installs::Updates>();
    let Some(update) = updates.and_then(|all| all.iter().find(|update| update.provider_id == agent.id)) else { return };
    let Some(latest) = &update.latest else { return };
    let provider_id = agent.id.clone();
    if update.skipped.as_ref() == Some(latest) {
        if form.button(&words.fill(SKIPPED, latest), "", words.say(AGAIN), Look::Bare) {
            form.orders.push(Order::tell::<installs::Skip>(installs::SkipParams { provider_id, version: None }));
        }
    } else if update.pending {
        let rect = form.line(&words.fill(LATEST, latest), "", 200.0);
        let (mut right, middle) = (rect.right(), rect.center().y);
        let takes = form.end(&mut right, middle, (None, words.say(UPDATE)), Look::Primary).clicked();
        if takes && update.state != UpdateState::Updating {
            let params = installs::ProviderParams { provider_id: provider_id.clone() };
            form.orders.push(Order::tell::<installs::Update>(params));
        }
        if form.end(&mut right, middle, (None, words.say(SKIP)), Look::Bare).clicked() {
            let version = Some(latest.clone());
            form.orders.push(Order::tell::<installs::Skip>(installs::SkipParams { provider_id, version }));
        }
    }
}

fn advanced(form: &mut Form, agent: &Provider) {
    let words = form.view.set.words;
    let provider = || installs::ProviderParams { provider_id: agent.id.clone() };
    if agent.enabled {
        let place = form.line(&words.fill(USE, &agent.name), "", 48.0).center();
        row::turn(form, agent, place);
    }
    newer(form, agent);
    if let Some(InstallState::Installed { .. }) = agent.install
        && form.sure(words.say(COPY_OF_BOITE), words.say(UNINSTALL))
    {
        form.orders.push(Order::tell::<installs::Uninstall>(provider()));
    }
    if let Some(program) = &agent.executable {
        form.fact(words.say(RUNS_FROM), program);
    }
    if agent.source == "user" && form.sure(words.say(ADDED), words.say(REMOVE)) {
        form.orders.push(Order::tell::<providers::RemoveLocal>(provider()));
    }
}
