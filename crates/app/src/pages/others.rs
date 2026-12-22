//! What the pages show besides settings: what is spent, what runs, the servers, the machines and the log.

use super::{Page, accounts, quotas};
use crate::{
    app::Order,
    form::{Field, Form},
    popover::meter,
    sheet::Look,
    store::Store,
    texts::Text,
    updates,
    words::Words,
};
use api::{
    Method, Time,
    brain::{self, Config},
    group, installs,
    keybindings::{self, Key, Keys},
    logs::{self, Level},
    mcp::{self, Way},
    resources,
    update::{self, Phase, StatusParams},
    usage::{self, HistoryParams},
};
use egui::{Rect, vec2};
use std::collections::BTreeMap;

const DAY: i64 = 86_400_000;
const OPEN: Text = Text("Open", "Ouvrir");
const READY: Text = Text("{} ready", "{} prêts");
const SPENT: Text = Text("Last 30 days", "30 derniers jours");
const NO_TURN: Text = Text("No turn finished in the last 30 days.", "Aucun tour terminé sur les 30 derniers jours.");
const TURNS: Text = Text("{} turns", "{} tours");
const TOKENS: Text = Text("{}k tokens", "{} k jetons");
const AT_RATES: Text = Text(
    "The amounts are what these tokens would cost at each model's public API rates. Not an invoice.",
    "Les montants sont ce que ces jetons coûteraient au tarif API public de chaque modèle. Pas une facture.",
);
const NO_SERVER: Text = Text("No servers installed.", "Aucun serveur installé.");
const REMOVE: Text = Text("Remove", "Supprimer");
const FOLDER: Text = Text("Brain folder", "Dossier du cerveau");
const FOLDER_HINT: Text = Text("Folder path", "Chemin du dossier");
const SHARE: Text = Text("Share instructions automatically", "Partager les instructions automatiquement");
const SHARE_ABOUT: Text = Text(
    "Adds instructions and the skill catalog to each turn. Manual /skill commands stay available while the folder is connected.",
    "Ajoute les instructions et le catalogue de compétences à chaque tour. Les commandes /compétence restent disponibles tant que le dossier est connecté.",
);
const VERSION: Text = Text("Version", "Version");
const SYSTEM: Text = Text("OS", "Système");
const NAME: Text = Text("Machine name", "Nom de la machine");
const LOOK: Text = Text("Check for updates", "Rechercher des mises à jour");
const INSTALL: Text = Text("Install {}", "Installer {}");
const BLOCKED: Text = Text(
    "This version cannot read the data of the newer one yet.",
    "Cette version ne sait pas encore lire les données de la nouvelle.",
);
const ALONE: Text = Text("This machine is in no group.", "Cette machine n'est dans aucun groupe.");
const LIVE: Text = Text("Running now", "En cours");
const IDLE: Text = Text("Nothing is running right now.", "Rien ne tourne en ce moment.");
const MEMORY: Text = Text("Memory", "Mémoire");
const PROCESSES: Text = Text("processes", "processus");
const KILL: Text = Text("Kill tree", "Tuer l'arborescence");
const LOG: Text = Text("Log", "Journal");
const NO_LINE: Text = Text("The log is empty.", "Le journal est vide.");
const COPY: Text = Text("Copy", "Copier");
const COPY_LOG: Text = Text("Anonymized log", "Journal anonymisé");

/// What stands over the settings of a page.
pub fn above(form: &mut Form, page: Page) {
    match page {
        Page::Home => home(form),
        Page::Accounts => accounts::show(form),
        Page::Limits => quotas(form),
        Page::Usage => learned::<usage::History>(form, SPENT, spent),
        Page::Mcp => learned::<mcp::List>(form, page.name(), servers),
        Page::Brain => learned::<brain::Get>(form, page.name(), brain),
        Page::Keyboard => learned::<keybindings::Get>(form, page.name(), keys),
        Page::Resources => learned::<resources::Machine>(form, MEMORY, memory),
        Page::Machines => {
            learned::<update::Get>(form, updates::TITLE, boite);
            learned::<group::Get>(form, page.name(), machines);
        }
        Page::Diagnostics => learned::<logs::Logs>(form, LOG, |form, all| log(form, all)),
        Page::General | Page::Appearance | Page::Advanced | Page::Experiments => {}
    }
}

/// And what stands under them.
pub fn below(form: &mut Form, page: Page) {
    match page {
        Page::Resources => learned::<resources::List>(form, LIVE, |form, all| running(form, all)),
        Page::Advanced => learned::<resources::Machine>(form, SYSTEM, |form, machine| {
            let os = machine.os_label.as_ref().unwrap_or(&machine.os);
            form.fact(form.view.set.words.say(SYSTEM), os);
            form.fact(form.view.set.words.say(NAME), &machine.hostname);
        }),
        _ => {}
    }
}

/// A card made from an answer of the core: a wait until it is there, or why there is none.
fn learned<M: Method>(form: &mut Form, title: Text, inside: impl FnOnce(&mut Form, &M::Answer)) {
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
        Some(format!("{} {}", quota.label, words.fill(crate::texts::LEFT, words.share(crate::limits::left(window)))))
    });
    let limits = left.collect::<Vec<_>>().join(" · ");
    form.card("", |form| {
        for (page, under) in [
            (Page::Accounts, words.fill(READY, ready)),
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

/// The last thirty days, as one.
pub fn month() -> HistoryParams {
    let now = Time::now();
    HistoryParams { edges: vec![Time(now.0 - 30 * DAY), now], provider_id: None, project_id: None }
}

fn spent(form: &mut Form, past: &usage::Past) {
    let words = form.view.set.words;
    let mut agents: BTreeMap<&str, (u64, u64, f64)> = BTreeMap::new();
    for row in &past.rows {
        let (turns, tokens, cost) = agents.entry(&row.provider_id).or_default();
        let used = &row.usage;
        *turns += row.turns;
        *tokens += used.input_tokens + used.output_tokens + used.cache_read_tokens + used.cache_write_tokens;
        *cost += used.cost_usd_equivalent.unwrap_or_default();
    }
    if agents.is_empty() {
        return form.note(words.say(NO_TURN), form.view.set.theme.muted);
    }
    for (agent, (turns, tokens, cost)) in agents {
        let cost = words.either(format!("${cost:.2}"), format!("{cost:.2} $").replace('.', ","));
        let said = [words.fill(TURNS, turns), words.fill(TOKENS, tokens.div_ceil(1000)), cost].join(" · ");
        form.fact(form.view.store.agent(agent), &said);
    }
    form.note(words.say(AT_RATES), form.view.set.theme.subtle);
}

fn servers(form: &mut Form, all: &mcp::Listed) {
    let words = form.view.set.words;
    if all.servers.is_empty() {
        form.note(words.say(NO_SERVER), form.view.set.theme.muted);
    }
    for server in &all.servers {
        let way = match &server.way {
            Way::Stdio { command, .. } => command,
            Way::Http { url, .. } => url,
        };
        // The arguments and the headers may hold a secret, so they are said nowhere.
        if form.switch(&server.name, way, server.enabled) {
            let params = mcp::ToggleParams { id: server.id.clone(), enabled: !server.enabled };
            form.orders.push(Order::change::<mcp::Toggle>(params));
        }
        if form.sure(way, words.say(REMOVE)) {
            form.orders.push(Order::change::<mcp::Remove>(mcp::ServerParams { id: server.id.clone() }));
        }
    }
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
        if form.switch(words.say(SHARE), words.say(SHARE_ABOUT), now.enabled) {
            form.orders.push(Order::change::<brain::Configure>(Config { enabled: !now.enabled, ..now.clone() }));
        }
    });
}

/// The keys of this window, then those a person chose for the others.
fn keys(form: &mut Form, chosen: &keybindings::Keybindings) {
    let words = form.view.set.words;
    for (name, keys) in [
        (words.search, "Ctrl K"),
        (words.new_conversation, "Ctrl N"),
        (words.sidebar, "Ctrl S"),
        (words.back, "Alt ←"),
        (words.forward, "Alt →"),
        (words.say(Text("Previous conversation", "Conversation précédente")), "Alt ↑"),
        (words.say(Text("Next conversation", "Conversation suivante")), "Alt ↓"),
    ] {
        form.fact(name, keys);
    }
    for (command, keys) in &chosen.bindings {
        let one = |key: &Key| match key {
            Key::Anywhere(key) | Key::Somewhere { key, .. } => key.clone(),
        };
        let said = match keys {
            None => "-".into(),
            Some(Keys::One(key)) => key.clone(),
            Some(Keys::Several(keys)) => keys.iter().map(one).collect::<Vec<_>>().join(", "),
        };
        form.fact(command, &said);
    }
    chosen.errors.iter().for_each(|error| form.note(error, form.view.set.theme.danger));
}

/// The version of Boite that runs, and the newer one when there is one.
fn boite(form: &mut Form, status: &update::Status) {
    let words = form.view.set.words;
    form.fact(words.say(VERSION), &status.current_version);
    let newer = status.version.clone().filter(|_| matches!(status.phase, Phase::Available | Phase::Error));
    if let Some(version) = newer {
        if form.button(&words.fill(INSTALL, &version), "", words.say(updates::ALL), Look::Primary) {
            form.orders.push(Order::tell::<update::Install>(update::InstallParams { version }));
        }
    } else if form.button(words.say(LOOK), "", words.say(LOOK), Look::Outline) {
        form.orders.push(Order::learn::<update::Get>(StatusParams { refresh: true }));
        form.orders.push(Order::learn::<installs::Updates>(installs::UpdatesParams { refresh: true }));
    }
    if status.blocked.is_some() {
        form.note(words.say(BLOCKED), form.view.set.theme.muted);
    }
    status.error.iter().for_each(|problem| form.note(problem, form.view.set.theme.danger));
}

fn machines(form: &mut Form, group: &Option<group::Group>) {
    let words = form.view.set.words;
    let Some(group) = group else { return form.note(words.say(ALONE), form.view.set.theme.muted) };
    for machine in &group.cores {
        let seen = machine.last_seen_at.map(|at| words.moment(at)).unwrap_or_default();
        form.fact(&machine.name, if machine.core_id == group.own { words.say(super::OURS) } else { &seen });
    }
}

fn memory(form: &mut Form, machine: &resources::MachineSnapshot) {
    let (set, words, all) = (form.view.set, form.view.set.words, &machine.memory);
    let used = all.total_bytes.saturating_sub(all.available_bytes.unwrap_or(all.total_bytes));
    let share = used as f32 / all.total_bytes.max(1) as f32;
    let said = format!("{} / {}", words.weight(used), words.weight(all.total_bytes));
    let rect = form.told(words.say(MEMORY), "", &said, 320.0);
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 7.0));
    meter(form.ui, set.theme, track, share, set.theme.foreground, &format!("{}: {said}", words.say(MEMORY)));
}

fn running(form: &mut Form, all: &[resources::ThreadResources]) {
    let words = form.view.set.words;
    let mut all: Vec<_> = all.iter().filter(|one| one.load.processes > 0).collect();
    all.sort_by_key(|one| std::cmp::Reverse(one.load.memory_bytes));
    if all.is_empty() {
        return form.note(words.say(IDLE), form.view.set.theme.muted);
    }
    for one in all {
        let load = &one.load;
        let said = format!("{} · {} {}", words.weight(load.memory_bytes), load.processes, words.say(PROCESSES));
        form.part(one.thread_id, true, |form| {
            if form.sure(&format!("{} · {said}", one.title), words.say(KILL)) {
                form.orders
                    .push(Order::change::<resources::KillTree>(resources::KillTreeParams { thread_id: one.thread_id }));
            }
        });
    }
}

fn log(form: &mut Form, records: &[logs::Record]) {
    let (set, words) = (form.view.set, form.view.set.words);
    if records.is_empty() {
        return form.note(words.say(NO_LINE), set.theme.muted);
    }
    let said = |record: &logs::Record, words: &Words| {
        let line = &record.line;
        format!("{} · {} · {} · {}", words.moment(line.at), line.source, line.event, line.message)
    };
    if form.button(words.say(COPY_LOG), "", words.say(COPY), Look::Outline) {
        let all: Vec<_> = records.iter().map(|record| said(record, words)).collect();
        form.orders.push(Order::Copy(all.join("\n")));
    }
    for record in records.iter().take(LINES) {
        let broken = matches!(record.line.level, Level::Error);
        form.note(&said(record, words), if broken { set.theme.danger } else { set.theme.muted });
    }
}

/// How many of the last lines of the log are shown.
const LINES: usize = 60;
