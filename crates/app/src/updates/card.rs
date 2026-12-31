//! The updates of this program in the settings: the version that runs and the one that is newer, the channel it follows,
//! what it is at, and the buttons for what comes next.

use super::{APP, RESTART, asks, look, percent};
use crate::{
    app::Order,
    desk::{
        Wish,
        update::{Phase, State, Step},
    },
    form::Form,
    pages::{
        policy,
        versions::{AT, BLOCKED, BY_HAND, CHANGES, LOOK, OFF, RELEASES},
    },
    popover::meter,
    sheet::Look,
    texts::{CANCEL, LOOKS, Text},
    theme::icon,
};
use api::{policy::Rule, update::Channel};
use chrono::{Local, TimeZone};
use egui::{Rect, vec2};

pub const CHANNEL: Text = Text("Release channel", "Canal de publication");
pub const RELEASE: Text = Text("Release", "Release");
pub const NIGHTLY: Text = Text("Nightly", "Nightly");
const IDLE: Text = Text("No update check has run yet.", "Aucune recherche de mise à jour n'a encore eu lieu.");
const CURRENT: Text = Text("Boite is up to date.", "Boite est à jour.");
const AVAILABLE: Text = Text("Version {} is available.", "La version {} est disponible.");
const READY: Text = Text("Version {} is ready to install.", "La version {} est prête à installer.");
const DOWNLOADING: Text = Text("Downloading {} of {}", "Téléchargement de {} sur {}");
const DOWNLOADED: Text = Text("Downloaded {}", "{} téléchargés");
const PROGRESS: Text = Text("App update download", "Téléchargement de la mise à jour de l'application");
const WAITING: Text = Text("Waiting for work to finish", "En attente de la fin du travail");
const INSTALLING: Text = Text(
    "Boite closes, then the installer starts. Agents carry on with their work",
    "Boite se ferme, puis l'installation démarre. Les agents poursuivent leur travail",
);
const FAILED: Text = Text("The update failed.", "La mise à jour a échoué.");
pub const ALONE: Text =
    Text("Install updates by itself when nothing runs", "Installer les mises à jour tout seul quand rien ne tourne");
const ALONE_ABOUT: Text = Text(
    "A release found by the check every six hours downloads and installs with no question, only while the window is in the tray and no conversation, queued message or process runs. Boite comes back in the tray. Otherwise it tries again once it is free. Agents keep their own switch on the Providers page.",
    "Une version trouvée par la vérification toutes les six heures se télécharge et s'installe sans rien demander, seulement quand la fenêtre est rangée dans la zone de notification et qu'aucune conversation, aucun message en attente ni aucun processus ne tourne. Boite revient dans la zone de notification. Sinon, il réessaie dès que tout est libre. Les agents gardent leur propre interrupteur dans la page Fournisseurs.",
);
pub const ALONE_KEY: &str = "autoInstallUpdates";

/// What it is at, in a sentence.
fn status(form: &Form, state: &State) -> String {
    let words = form.view.set.words;
    let of = |text| words.fill(text, state.version.as_deref().unwrap_or_default());
    match state.phase {
        Phase::Idle => words.say(IDLE).into(),
        Phase::Checking => words.say(LOOKS).into(),
        Phase::Current => words.say(CURRENT).into(),
        Phase::Blocked => of(BLOCKED),
        Phase::Available => of(AVAILABLE),
        Phase::Ready => of(READY),
        Phase::Waiting => words.say(WAITING).into(),
        Phase::Installing => words.say(INSTALLING).into(),
        Phase::Failed => words.say(FAILED).into(),
        Phase::Downloading => {
            let here = words.weight(state.received);
            match state.total {
                Some(total) => words.say(DOWNLOADING).replacen("{}", &here, 1).replacen("{}", &words.weight(total), 1),
                None => words.fill(DOWNLOADED, here),
            }
        }
    }
}

/// `is_free` says whether no agent of this machine is being updated, which a restart would cut.
pub fn show(form: &mut Form, state: &State, is_free: bool) {
    let words = form.view.set.words;
    let lock = policy::lock(&form.view, &[Rule::UpdatesApp]);
    let is_off = policy::forbids(form.view.store, Rule::UpdatesApp);
    let newer = state.version.as_ref().filter(|_| state.phase != Phase::Blocked);
    let version = newer.map_or(state.current.clone(), |newer| format!("{} → {newer}", state.current));
    form.fact("Boite", &version);
    let is_held = is_off || matches!(state.phase, Phase::Waiting | Phase::Installing);
    form.lock(lock.clone().filter(|_| is_off));
    form.part("channel", !is_held, |form| {
        let all = [(Channel::Stable, words.say(RELEASE).into()), (Channel::Nightly, words.say(NIGHTLY).into())];
        if let Some(channel) = form.pick(words.say(CHANNEL), "", &all, state.channel) {
            form.orders.push(match channel {
                Channel::Nightly => Order::Desk(Wish::Nightly),
                Channel::Stable => asks(Step::Follow(channel)),
            });
        }
    });
    if is_off {
        form.told(words.say(OFF), "", "", 0.0);
    } else {
        at(form, state, is_free);
    }
    alone(form, lock);
}

/// What it is at, and what may be done about it.
fn at(form: &mut Form, state: &State, is_free: bool) {
    let words = form.view.set.words;
    let checked = state.checked.filter(|_| state.phase != Phase::Checking);
    let checked = checked.and_then(|at| Local.timestamp_millis_opt(at.0).single());
    let checked = checked.map_or(String::new(), |at| words.fill(AT, words.time(&at)));
    let rect = form.told(&status(form, state), "", &checked, 330.0);
    let (mut right, middle) = (rect.right(), rect.center().y);
    match state.phase {
        Phase::Waiting if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Outline).clicked() => {
            form.orders.push(asks(Step::Cancel));
        }
        // What an agent is brought with ends with the core.
        Phase::Ready
            if is_free && form.end(&mut right, middle, (None, words.say(RESTART)), Look::Primary).clicked() =>
        {
            form.orders.push(asks(Step::Install));
        }
        Phase::Available | Phase::Failed
            if state.version.is_some()
                && form.end(&mut right, middle, (Some(icon::DOWNLOAD), words.say(APP)), Look::Primary).clicked() =>
        {
            form.orders.push(asks(Step::Bring));
        }
        _ => {}
    }
    if !state.is_busy() && form.end(&mut right, middle, (Some(icon::REFRESH), words.say(LOOK)), Look::Outline).clicked()
    {
        form.orders.extend(look::everywhere(form.view.machines));
    }
    if state.phase == Phase::Downloading {
        let place = form.more(14.0);
        let track = Rect::from_center_size(place.center(), vec2(place.width(), 3.0));
        let theme = form.view.set.theme;
        meter(form.ui, theme, track, percent(state).unwrap_or(0.0) / 100.0, theme.accent, words.say(PROGRESS));
    }
    if let Some(why) = &state.why {
        form.note(&why.say(words), form.view.set.theme.danger);
    }
    let page = match (&state.version, state.channel) {
        (Some(version), _) => format!("{RELEASES}/tag/v{version}"),
        (None, Channel::Stable) => format!("{RELEASES}/latest"),
        (None, Channel::Nightly) => RELEASES.into(),
    };
    let link = if state.why.is_some() { Some(BY_HAND) } else { state.version.as_ref().map(|_| CHANGES) };
    if let Some(link) = link {
        let place = form.more(34.0);
        let mut left = place.left() - 10.0;
        if form.start(&mut left, place.center().y - 4.0, (Some(icon::OUT), words.say(link)), Look::Bare).clicked() {
            form.orders.push(Order::Visit(page));
        }
    }
}

/// Whether it installs what is newer with nobody there, which is a setting of the machine.
fn alone(form: &mut Form, lock: Option<String>) {
    let words = form.view.set.words;
    let Some(on) = form.view.store.settings.get(ALONE_KEY).and_then(serde_json::Value::as_bool) else { return };
    form.about(words.say(ALONE_ABOUT));
    let is_free = lock.is_none();
    form.lock(lock);
    form.part("alone", is_free, |form| {
        if form.switch(words.say(ALONE), "", on) {
            form.orders.push(Order::Set(ALONE_KEY, (!on).into()));
        }
    });
}
