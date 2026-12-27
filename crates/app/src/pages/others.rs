//! What the pages show besides settings: what is spent, what runs, the servers, the machines and the log.

use super::{
    Page, accounts, archived, browser, diagnostics, hooks, keyboard, limits, policy, reach, resources, secrets, system,
    tasks, telemetry, transcripts, usage, versions,
};
use crate::{
    app::Order,
    form::{Field, Form},
    sheet::Look,
    store::Store,
    texts::{OPEN, Text},
    updates,
};
use api::{
    Method,
    brain::{self, Config},
    update,
};

const ONE_READY: Text = Text("{} ready", "{} prêt");
const READY: Text = Text("{} ready", "{} prêts");
const FOLDER: Text = Text("Brain folder", "Dossier du cerveau");
const FOLDER_HINT: Text = Text("Folder path", "Chemin du dossier");
const SHARE: Text = Text("Share instructions automatically", "Partager les instructions automatiquement");
const SHARE_ABOUT: Text = Text(
    "Adds instructions and the skill catalog to each turn. Manual /skill commands stay available while the folder is connected.",
    "Ajoute les instructions et le catalogue de compétences à chaque tour. Les commandes /compétence restent disponibles tant que le dossier est connecté.",
);

/// What stands over the settings of a page.
pub fn above(form: &mut Form, page: Page) {
    match page {
        Page::Home => home(form),
        Page::Accounts => accounts::show(form),
        Page::Limits => limits::show(form),
        Page::Usage => usage::show(form),
        Page::Brain => learned::<brain::Get>(form, page.name(), brain),
        Page::Keyboard => keyboard::show(form),
        Page::Browser => browser::show(form),
        Page::Machines => boites(form),
        Page::Tasks => tasks::show(form),
        Page::Diagnostics => diagnostics::show(form),
        Page::General
        | Page::Archived
        | Page::Mcp
        | Page::Extensions
        | Page::Voice
        | Page::Appearance
        | Page::Advanced
        | Page::Resources
        | Page::Experiments => {}
    }
}

/// And what stands under them.
pub fn below(form: &mut Form, page: Page) {
    match page {
        Page::General => {
            transcripts::show(form);
            telemetry::show(form);
            policy::show(form);
        }
        Page::Archived => archived::show(form),
        Page::Accounts => secrets::show(form),
        Page::Brain => hooks::show(form),
        Page::Limits => limits::gateway::configure(form),
        Page::Resources => resources::show(form),
        Page::Advanced => {
            reach::show(form);
            system::show(form);
        }
        _ => {}
    }
}

/// A card made from an answer of the core: a wait until it is there, or why there is none.
pub fn learned<M: Method>(form: &mut Form, title: Text, inside: impl FnOnce(&mut Form, &M::Answer)) {
    let answer = form.view.store.facts.of::<M>();
    form.card(form.view.set.words.say(title), |form| match answer {
        None => form.wait(),
        Some(Err(reason)) => form.note(reason, form.view.set.theme.danger),
        Some(Ok(answer)) => inside(form, answer),
    });
}

fn home(form: &mut Form) {
    let (words, store) = (form.view.set.words, form.view.store);
    let ready = store.providers.iter().filter(|agent| agent.enabled && agent.available).count();
    let left = crate::limits::shown(store).into_iter().filter_map(|quota| {
        let window = crate::limits::first(quota)?;
        Some(format!(
            "{} {}",
            words.account(&quota.label),
            words.fill(crate::texts::LEFT, words.share(crate::limits::left(window)))
        ))
    });
    let limits = left.collect::<Vec<_>>().join(" · ");
    form.card("", |form| {
        for (page, under) in [
            (Page::Accounts, words.fill(if ready < 2 { ONE_READY } else { READY }, ready)),
            (Page::Limits, limits),
            (Page::Machines, version(store).unwrap_or_default()),
        ] {
            let name = words.say(page.name());
            let wide = crate::form::button_wide(form.view.set, words.say(OPEN));
            let rect = form.told(name, "", &under, wide);
            if crate::form::button(form.ui, form.view.set, rect, (name, words.say(OPEN)), Look::Outline) {
                form.orders.push(Order::Setting(page, None));
            }
        }
    });
}

fn version(store: &Store) -> Option<String> {
    Some(format!("Boite {}", store.facts.known::<update::Get>()?.current_version))
}

fn brain(form: &mut Form, status: &brain::Status) {
    let (words, now) = (form.view.set.words, &status.config);
    let field = Field { wide: 420.0, hint: words.say(FOLDER_HINT), ..Field::default() };
    let path = now.path.clone().unwrap_or_default();
    if let Some(path) = form.field(words.say(FOLDER), "", &path, field) {
        let path = (!path.trim().is_empty()).then(|| path.trim().into());
        form.orders.push(Order::change::<brain::Configure>(Config { path, ..now.clone() }));
    }
    form.part("share", now.path.is_some(), |form| {
        form.about(words.say(SHARE_ABOUT));
        if form.switch(words.say(SHARE), "", now.enabled) {
            form.orders.push(Order::change::<brain::Configure>(Config { enabled: !now.enabled, ..now.clone() }));
        }
    });
}

/// This program, when a package brought it, and the core where it has an update of its own.
fn boites(form: &mut Form) {
    let Some(state) = form.view.store.update.as_ref() else {
        return learned::<update::Get>(form, updates::TITLE, versions::card);
    };
    let is_free = updates::is_free(form.view.store);
    form.card(form.view.set.words.say(updates::TITLE), |form| updates::card::show(form, state, is_free));
    let has_own = |status: &&update::Status| status.mode == update::Mode::Systemd;
    if form.view.store.facts.known::<update::Get>().filter(has_own).is_some() {
        learned::<update::Get>(form, versions::SERVER, versions::card);
    }
}
