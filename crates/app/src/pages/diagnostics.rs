//! What this machine wrote down about its own problems: how many there were, what they are, the file to give to somebody
//! who can help, and the log itself.

use super::{others::learned, saved::Saved};
use crate::{
    app::{Order, View},
    form::{CONTROL, Form, button, button_wide},
    sheet::Look,
    texts::{ERROR, STATUS, SYSTEM, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::logs::{Export, Level, Origin, Summarize, Summary, Trouble, lasted};
use egui::{Rect, Sense, WidgetInfo, accesskit::Role, pos2, vec2};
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
const EXPORT_NAME: Text = Text("Export anonymized logs", "Exporter les journaux anonymisés");
const EXPORT_HINT: Text = Text(
    "The last 24 hours in one text file a developer can read: environment, grouped problems, conversations and the timeline.",
    "Les dernières 24 heures dans un fichier texte lisible par un développeur\u{a0}: environnement, problèmes regroupés, conversations et chronologie.",
);
const FACTS: Text = Text("This machine", "Cette machine");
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
/// The line of the two buttons.
const BUTTONS: f32 = CONTROL + 28.0;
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
    let place = form.room(if is_calm { 66.0 } else { 44.0 });
    let middle = place.top() + 22.0;
    let set = form.view.set;
    let line = |text: &str, face, ink| set.line(text, Theme::text(face, TEXT_META, ink), f32::INFINITY);
    // Only the number has the colour: the word beside it says of what.
    let counts = all.map(|level| {
        let said = counted(words, level, count(level));
        let (number, word) = said.rsplit_once(' ').unwrap_or((&said, ""));
        let bright = if level == Level::Error { theme.danger } else { theme.foreground };
        let quiet = if matches!(level, Level::Info | Level::Debug) { theme.subtle } else { theme.muted };
        let (number, word) = (line(number, Face::Title, bright), line(word, Face::Text, quiet));
        let wide = number.size().x + 4.0 + word.size().x;
        (level, said, (number, bright), (word, quiet), wide)
    });
    let room = place.width() - counts.iter().map(|(.., wide)| wide + GAP).sum::<f32>();
    let since = set.line(words.say(DAY), Theme::text(Face::Text, TEXT_META, theme.muted), room.max(0.0));
    form.read(pos2(place.left(), middle - since.size().y / 2.0), since, theme.muted);
    let mut right = place.right();
    for (level, said, (number, bright), (word, quiet), wide) in counts.into_iter().rev() {
        let tall = word.size().y;
        let ground = Rect::from_min_size(pos2(right - wide, middle - tall / 2.0), vec2(wide, tall));
        let read = form.ui.interact(ground, form.ui.scope_id().with(("count", level as u8)), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        form.ui.painter().galley(pos2(right - word.size().x, ground.top()), word, quiet);
        form.ui.painter().galley(ground.min, number, bright);
        right = ground.left() - GAP;
    }
    if is_calm {
        let calm = line(words.say(CALM), Face::Text, theme.subtle);
        form.read(pos2(place.left(), middle + 12.0), calm, theme.subtle);
    }
    let saved = Saved::of(form, "diagnostics");
    // The two things to do with them are side by side, the one that reaches somebody first.
    let place = form.room(BUTTONS);
    let (mut left, middle) = (place.left(), place.center().y);
    report::button(form, &mut left, middle);
    let export = form.start(&mut left, middle, (Some(icon::DOWNLOAD), words.say(EXPORT_NAME)), Look::Outline);
    if export.on_hover_text(words.say(EXPORT_HINT)).clicked() && !saved.is_busy() {
        // The core takes out of it what is personal.
        form.orders.push(saved.save::<Export>(Default::default(), "boite-diagnostics.txt", |file| file.text));
    }
    saved.show(form);
    report::show(form);
    let of = &day.environment;
    if form.folds(words.say(FACTS), &format!("{} · {}", of.version, of.platform)) {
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
    let (rect, open) = form.folded("problem", &one.name);
    let ink = if one.level == Level::Error { theme.danger } else { theme.muted.lerp_to_gamma(theme.danger, 0.55) };
    let (set, middle) = (view.set, rect.center().y);
    let said = set.line(level(words, one.level), Theme::text(Face::Title, TEXT_META, ink), rect.width() / 3.0);
    let after = rect.left() + said.size().x.max(44.0) + 10.0;
    form.read(pos2(rect.left(), middle - said.size().y / 2.0), said, ink);
    let mut right = rect.right();
    for said in [seen, format!("{}×", words.grouped(one.count as u64))] {
        form.end_words(&mut right, middle, (None, &said), theme.muted);
    }
    let name = Theme::text(Face::Text, TEXT_BODY, theme.foreground);
    let name = set.line(&*one.name, name, right - after);
    form.ui.painter().galley(pos2(after, middle - name.size().y / 2.0), name, theme.foreground);
    if !open {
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
