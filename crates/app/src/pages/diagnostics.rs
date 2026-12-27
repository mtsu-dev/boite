//! What this machine wrote down about its own problems: how many there were, what they are, the file to give to somebody
//! who can help, and the log itself.

use super::{others::learned, saved::Saved};
use crate::{
    app::{Order, View},
    form::{Form, button, button_wide},
    sheet::Look,
    texts::{ERROR, EXPORT, STATUS, SYSTEM, Text},
    theme::{Face, TEXT_BODY, Theme, icon},
    words::Words,
};
use api::logs::{Export, Level, Origin, Summarize, Summary, Trouble, lasted};
use egui::{Rect, pos2, vec2};
use std::{cmp::Reverse, collections::BTreeMap};

mod events;
mod log;
mod report;

pub use log::TITLE as LOG;
pub use report::TITLE as REPORT;

const STATE_HINT: Text = Text(
    "How many errors, warnings, info and detail lines this machine logged in the last 24 hours.",
    "Le nombre d'erreurs, d'avertissements, d'infos et de détails que cette machine a consignés ces dernières 24 heures.",
);
pub const DAY: Text = Text("Last 24 hours", "Dernières 24 heures");
const CALM: Text =
    Text("No warning or error in the last 24 hours.", "Aucun avertissement ni erreur ces dernières 24 heures.");
const EXPORT_NAME: Text = Text("Anonymized logs", "Journaux anonymisés");
const EXPORT_HINT: Text = Text(
    "The last 24 hours in one text file a developer can read: environment, grouped problems, conversations and the timeline.",
    "Les dernières 24 heures dans un fichier texte lisible par un développeur\u{a0}: environnement, problèmes regroupés, conversations et chronologie.",
);
const FACTS: Text = Text("Version, system and files", "Version, système et fichiers");
const UPTIME: Text = Text("Core running for", "Cœur lancé depuis");
const FILES: Text = Text("Log files", "Fichiers de journal");
const NO_FILE: Text = Text("No log file yet", "Aucun fichier de journal pour le moment");
const PROBLEMS: Text = Text("Problems", "Problèmes");
const PROBLEMS_HINT: Text = Text(
    "Warnings and errors of the last 24 hours, grouped by kind, errors first.",
    "Avertissements et erreurs des dernières 24 heures, regroupés par type, erreurs en premier.",
);
const LAST_SEEN: Text = Text("last seen {}", "vu en dernier {}");
const LOGGED: Text = Text("Logged by {}, event {event}", "Consigné par {}, événement {event}");
const MISSING: Text = Text("not on this machine", "absent de cette machine");
/// Between one count and the next.
const GAP: f32 = 16.0;
const WARNING: Text = Text("Warning", "Avertissement");

pub fn show(form: &mut Form) {
    form.about(form.view.set.words.say(STATE_HINT));
    learned::<Summarize>(form, STATUS, state);
    let Some(day) = form.view.store.facts.known::<Summarize>() else { return log::show(form) };
    let found = grouped(&form.view, &day.problems);
    // The counts already say that a day was calm.
    if !found.is_empty() {
        let words = form.view.set.words;
        form.about(words.say(PROBLEMS_HINT));
        form.card(words.say(PROBLEMS), |form| {
            for one in &found {
                form.part((one.level == Level::Error, &one.name), true, |form| problem(form, one));
            }
        });
    }
    log::show(form);
}

fn state(form: &mut Form, day: &Summary) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let count = |level| day.counts.get(&level).copied().unwrap_or_default();
    let all = [Level::Error, Level::Warn, Level::Info, Level::Debug];
    let is_calm = count(Level::Error) + count(Level::Warn) == 0;
    let said = all.map(|level| {
        let ink = if level == Level::Error && count(level) > 0 { theme.danger } else { theme.foreground };
        let said = counted(words, level, count(level));
        (form.view.set.line(said, Theme::text(Face::Text, TEXT_BODY, ink), f32::INFINITY), ink)
    });
    let wide = said.iter().map(|(said, _)| said.size().x + GAP).sum::<f32>() - GAP;
    let place = form.told(words.say(DAY), "", if is_calm { words.say(CALM) } else { "" }, wide);
    let mut at = place.left_center();
    for (said, ink) in said {
        let wide = said.size().x + GAP;
        form.read(at - vec2(0.0, said.size().y / 2.0), said, ink);
        at.x += wide;
    }
    let saved = Saved::of(form, "diagnostics");
    form.about(words.say(EXPORT_HINT));
    form.part("export", !saved.is_busy(), |form| {
        if form.button(words.say(EXPORT_NAME), "", words.say(EXPORT), Look::Outline) {
            // The core takes out of it what is personal.
            form.orders.push(saved.save::<Export>(Default::default(), "boite-diagnostics.txt", |file| file.text));
        }
    });
    saved.show(form);
    report::show(form);
    let of = &day.environment;
    if form.unfold(&format!("{} · {} · {}", words.say(FACTS), of.version, of.platform)) {
        form.fact("Boite", &format!("{} · {}", of.version, of.channel));
        form.fact(words.say(SYSTEM), &format!("{} {} · {}", of.platform, of.os_release, of.arch));
        form.fact(words.say(UPTIME), &lasted(of.uptime_ms as f64));
        let files: Vec<_> =
            day.log_files.iter().map(|file| format!("{} {}", file.name, words.weight(file.bytes))).collect();
        form.fact(words.say(FILES), if files.is_empty() { words.say(NO_FILE) } else { "" });
        for file in files {
            form.remark(&file, theme.muted);
        }
    }
}

fn counted(words: &Words, level: Level, count: usize) -> String {
    let is_one = count == 1 || words.french && count == 0;
    let (one, many) = match level {
        Level::Error => (Text("error", "erreur"), Text("errors", "erreurs")),
        Level::Warn => (Text("warning", "avertissement"), Text("warnings", "avertissements")),
        Level::Info => (Text("info", "info"), Text("info", "infos")),
        Level::Debug => (Text("detail", "détail"), Text("details", "détails")),
    };
    format!("{} {}", words.grouped(count as u64), words.say(if is_one { one } else { many }))
}

pub fn level(words: &Words, level: Level) -> &'static str {
    words.say(match level {
        Level::Error => ERROR,
        Level::Warn => WARNING,
        Level::Info => Text("Info", "Info"),
        Level::Debug => Text("Detail", "Détail"),
    })
}

pub fn origin(words: &Words, origin: Origin) -> &'static str {
    words.say(match origin {
        Origin::Core => super::system::CORE,
        Origin::Shell => Text("Desktop app", "Application de bureau"),
        Origin::Ui => Text("Interface", "Interface"),
    })
}

/// The problems that one sentence says.
struct Found<'a> {
    name: String,
    level: Level,
    count: usize,
    /// The latest first.
    kinds: Vec<&'a Trouble>,
}

/// One for each sentence, the errors first, then the latest.
fn grouped<'a>(view: &View, all: &'a [Trouble]) -> Vec<Found<'a>> {
    let mut found = BTreeMap::<(Reverse<Level>, String), Found>::new();
    for one in all {
        let name = events::said(view, one);
        let into = found.entry((Reverse(one.level), name.clone()));
        let into = into.or_insert(Found { name, level: one.level, count: 0, kinds: Vec::new() });
        into.count += one.count;
        into.kinds.push(one);
    }
    let mut found: Vec<_> = found.into_values().collect();
    for one in &mut found {
        one.kinds.sort_by_key(|kind| Reverse(kind.last_at));
    }
    found.sort_by_key(|one| (Reverse(one.level), Reverse(one.kinds[0].last_at)));
    found
}

fn problem(form: &mut Form, one: &Found) {
    let (view, words, theme) = (form.view, form.view.set.words, form.view.set.theme);
    let seen = words.fill(LAST_SEEN, words.past(one.kinds[0].last_at));
    let under = format!("{} · {}× · {seen}", level(words, one.level), words.grouped(one.count as u64));
    let sign = if one.level == Level::Error { (icon::ALERT, theme.danger) } else { (icon::WARNING, theme.muted) };
    if !form.unfold_sign(sign, &one.name, &under) {
        return;
    }
    for kind in &one.kinds {
        form.remark(&kind.message, theme.foreground);
        let logged = words.fill(LOGGED, origin(words, kind.origin)).replace("{event}", &kind.event);
        form.remark(&format!("{logged} · {}×", words.grouped(kind.count as u64)), theme.muted);
        for id in &kind.thread_ids {
            match view.store.thread(*id) {
                Some(thread) => link(form, &thread.title, Order::Show(crate::app::Shown::Thread(*id))),
                None => form.remark(&format!("{id} · {}", words.say(MISSING)), theme.muted),
            }
        }
    }
    form.more(8.0);
}

/// A conversation by its name, which a press opens.
pub fn link(form: &mut Form, title: &str, order: Order) {
    let place = form.more(32.0);
    let wide = button_wide(form.view.set, title).min(place.width());
    let place =
        Rect::from_min_max(pos2(place.left() - 8.0, place.top()), pos2(place.left() - 8.0 + wide, place.bottom()));
    if button(form.ui, form.view.set, place, (title, title), Look::Link) {
        form.orders.push(order);
    }
}
