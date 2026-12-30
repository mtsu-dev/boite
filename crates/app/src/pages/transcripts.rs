//! What the machine keeps of a conversation as it ages: the mode a person picks, what it does and when, and what it
//! would free. Nothing is saved before they have seen that.

use super::table::value;
use crate::{
    app::{Order, View},
    facts::{Fact, Mark},
    form::{Form, hand, keep},
    sheet::Look,
    store::News,
    texts::{APPLY, Text},
    theme::{Face, Theme, icon},
    words::Words,
};
use api::{
    rules::Whole,
    settings::{TranscriptMode as Mode, TranscriptPolicy, TranscriptStorage},
    transcripts::{Automatic, CompactUnlinked, Forecast, Preview, PreviewParams, Read, UnlinkedParams},
};
use egui::{Align2, Color32, Id, Painter, Pos2};
use std::time::Duration;

mod compare;

pub(super) use compare::{delay, when};

pub const TITLE: Text = Text("Conversation storage", "Stockage des conversations");
const INFO: Text = Text(
    "What this machine keeps of a conversation as it ages. A compacted conversation keeps every message, the reasoning, every tool call with its output and every error; the agent's own files of it are compressed.",
    "Ce que cette machine garde d'une conversation avec le temps. Une conversation compactée garde chaque message, le raisonnement, chaque appel d'outil avec sa sortie et chaque erreur\u{a0}; les fichiers de l'agent lui-même sont compressés.",
);
pub(super) const MODE: Text = Text("As it ages", "Avec le temps");
/// Each with what it does.
pub(super) const MODES: [(Mode, Text, Text); 4] = [
    (
        Mode::Delete,
        Text("Delete", "Suppression"),
        Text(
            "This preset erases a deleted conversation after 7 days",
            "Ce préréglage efface une conversation supprimée après 7 jours",
        ),
    ),
    (
        Mode::Classic,
        Text("Classic", "Classique"),
        Text("A deleted conversation stays, compacted", "Une conversation supprimée reste, compactée"),
    ),
    (
        Mode::Storage,
        Text("Storage", "Stockage"),
        Text("Everything stays, compacted after 30 days", "Tout reste, compacté après 30 jours"),
    ),
    (Mode::Custom, Text("Custom", "Personnalisé"), Text("You set each delay", "Vous réglez chaque délai")),
];
const NONE: Text = Text(
    "No mode picked yet: nothing is compacted. Pick one to see what it would free.",
    "Aucun mode choisi\u{a0}: rien n'est compacté. Choisissez-en un pour voir ce qu'il libérerait.",
);
const NOW: Text = Text("Current mode: {}", "Mode actuel\u{a0}: {}");
const AT_ONCE: Text = Text("Once deleted", "Dès la suppression");
const DELETED: Text = Text("Deleted for {}", "Supprimé depuis {}");
const QUIET: Text = Text("Quiet for {}", "Sans activité depuis {}");
const AFTER: Text = Text("After that", "Ensuite");
const COMPACTED: Text = Text("Compacted", "Compacté");
const STILL_OPEN: Text = Text("Compacted, still open", "Compacté, toujours ouvert");
const IMAGES: Text = Text("Images erased", "Images effacées");
const ERASED: Text = Text("Erased", "Effacé");
const KEPT: Text = Text("Kept for audits", "Gardé pour les audits");
const WHOLE: Text = Text("Kept whole", "Gardé entier");
const FREES: Text = Text("Frees about {}", "Libère environ {}");
const NOTHING: Text = Text("Nothing to free today", "Rien à libérer aujourd'hui");
const COUNTS: Text =
    Text("{} conversations compacted, {erase} erased", "{} conversations compactées, {erase} effacées");
const MEASURING: Text = Text("Measuring what this mode would free", "Mesure de ce que ce mode libérerait");
const RUNNING: Text = Text("Working: {} left, {size} freed", "En cours\u{a0}: {} restants, {size} libérés");
const FINISHED: Text = Text("Last pass freed {}", "Dernier passage\u{a0}: {} libérés");
const STOPPED: Text = Text("Last pass stopped: {}", "Dernier passage arrêté\u{a0}: {}");
const ERASES: Text = Text("Apply and erase {} conversations", "Appliquer et effacer {} conversations");
const UNLINKED: Text = Text(
    "{} in {count} agent sessions no conversation uses",
    "{} dans {count} sessions d'agent qu'aucune conversation n'utilise",
);
const UNLINKED_TIP: Text = Text(
    "Left by conversations erased before a mode was picked, and by agents working for other agents. Compacting keeps them for audits; nothing here erases them.",
    "Laissées par des conversations effacées avant le choix d'un mode, et par des agents au service d'autres agents. Les compacter les garde pour les audits\u{a0}; rien ici ne les efface.",
);
const PACK: Text = Text("Compact them", "Les compacter");
pub(super) const ALWAYS: Text =
    Text("Compact sessions no conversation uses", "Compacter les sessions qu'aucune conversation n'utilise");
const ALWAYS_HINT: Text = Text(
    "After 7 days without activity, in ~/.claude and ~/.codex too. A terminal can no longer resume a session once it is compacted.",
    "Après 7 jours sans activité, dans ~/.claude et ~/.codex aussi. Un terminal ne peut plus reprendre une session une fois compactée.",
);
const ALWAYS_FREES: Text =
    Text("Today it would free about {} ({count}).", "Aujourd'hui, cela libérerait environ {} ({count}).");
const KEY: &str = "transcriptStorage";
/// How long a person has not typed when what their days would free is measured.
const PAUSE: f64 = 0.4;

/// What a person looks at before it is saved.
#[derive(Clone, Default)]
struct Hand {
    /// Nothing while it is the saved one.
    mode: Option<Mode>,
    custom: Option<TranscriptPolicy>,
    changed: f64,
    /// Under what the last forecast was asked, and of what.
    asked: Option<(Mark, TranscriptPolicy)>,
    ran: bool,
    /// Days that cannot be.
    wrong: bool,
}

pub fn show(form: &mut Form) {
    let (words, view) = (form.view.set.words, form.view);
    let id = Id::unique("transcripts");
    let mut mine: Hand = hand(form.ui.ctx(), view.store, id);
    let saved = serde_json::from_value::<TranscriptStorage>(value(&view, KEY).clone()).ok();
    if let Some(saved) = &saved {
        // The core has what was applied: what it says next is followed again.
        mine.mode.take_if(|mode| *mode == saved.mode);
        mine.custom.take_if(|custom| Some(*custom) == saved.custom);
    }
    let forecast = mine.asked.and_then(|(mark, _)| view.store.facts.to::<Preview>(mark));
    form.about(words.say(INFO));
    let total = forecast.and_then(Result::ok).map(|now| words.weight(now.total_bytes));
    let title = words.say(TITLE);
    form.card(&total.map_or_else(|| title.into(), |total| format!("{title} · {total}")), |form| {
        inside(form, &mut mine, saved.as_ref(), forecast);
    });
    keep(form.ui.ctx(), view.store, id, mine);
}

fn inside(
    form: &mut Form,
    mine: &mut Hand,
    saved: Option<&TranscriptStorage>,
    forecast: Option<Result<&Forecast, &str>>,
) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let applied = saved.map(|saved| saved.mode);
    let picked = mine.mode.or(applied);
    let custom = mine.custom.or(saved.and_then(|saved| saved.custom)).unwrap_or_else(|| usual(&form.view));
    let names = MODES.map(|(mode, name, _)| (Some(mode), words.say(name).to_string()));
    form.signs(sign, 14.0);
    if let Some(mode) = form.ways(words.say(MODE), &names, picked) {
        mine.mode = mode;
        mine.changed = 0.0;
        if mode == Some(Mode::Custom) {
            form.begin_open(words.say(compare::TITLE));
        }
    }
    // The mode under the pointer says what it does before it is picked.
    let said = MODES.iter().find(|(mode, ..)| Some(*mode) == picked);
    let said = form.pointed.take().and_then(|nth| MODES.get(nth)).or(said);
    form.remark(said.map_or(words.say(NONE), |(_, _, line)| words.say(*line)), theme.muted);
    let policy = picked.map(|mode| policy(mode, custom));
    if let Some((_, name, _)) = MODES.iter().find(|(mode, ..)| Some(*mode) == applied && applied != picked) {
        form.remark(&words.fill(NOW, words.say(*name)), theme.muted);
    }
    if let Some(policy) = policy {
        for (when, what) in life(words, &policy) {
            form.remark(&format!("{when} · {}", words.say(what)), theme.foreground);
        }
        ask(form, mine, policy);
        gain(form, mine, (saved, policy, custom), forecast);
    }
    compare::show(form, mine, (picked, custom));
    let Some(saved) = saved else { return };
    let forecast = forecast.and_then(Result::ok);
    unlinked(form, forecast);
    let features = &form.view.store.features;
    if features.get("unlinkedSessions").and_then(serde_json::Value::as_bool) == Some(true)
        && form.switch(
            words.say(ALWAYS),
            &always(words, forecast.filter(|_| !saved.unlinked).map(|now| now.automatic)),
            saved.unlinked,
        )
    {
        put(form, &TranscriptStorage { unlinked: !saved.unlinked, ..saved.clone() });
        mine.asked = None;
    }
}

/// What it does and what that costs, with what it would free until it is on.
fn always(words: &Words, now: Option<Automatic>) -> String {
    let hint = words.say(ALWAYS_HINT);
    now.filter(|now| now.sessions > 0).map_or_else(
        || hint.into(),
        |now| {
            let frees = words.fill(ALWAYS_FREES, words.weight(now.freed_bytes));
            let count = format!("{} session{}", now.sessions, if now.sessions == 1 { "" } else { "s" });
            format!("{hint} {}", frees.replace("{count}", &count))
        },
    )
}

fn sign(painter: &Painter, at: Pos2, nth: usize, ink: Color32) {
    let sign = [icon::TRASH, icon::ARCHIVE, icon::DRIVE, icon::SLIDERS][nth.min(3)];
    painter.text(at, Align2::CENTER_CENTER, sign, Theme::text(Face::Icon, 14.0, ink).font_id, ink);
}

fn put(form: &mut Form, storage: &TranscriptStorage) {
    form.orders.push(Order::Set(KEY, serde_json::json!(storage)));
}

/// Before there were modes: nothing is packed, and one that was deleted leaves after the days of its own setting.
fn usual(view: &View) -> TranscriptPolicy {
    let days = crate::menu::days(view.store, "threadDeletionRetentionDays", 30) as u32;
    TranscriptPolicy { deleted_erase_days: (days > 0).then_some(Whole(days)), ..TranscriptPolicy::default() }
}

/// The days of each mode, as the core has them.
fn policy(mode: Mode, custom: TranscriptPolicy) -> TranscriptPolicy {
    let [idle, compact, erase, images] = match mode {
        Mode::Delete => [None, Some(0), Some(7), Some(7)],
        Mode::Classic => [None, Some(7), None, Some(30)],
        Mode::Storage => [Some(30), Some(30), None, None],
        Mode::Custom => return custom,
    }
    .map(|days| days.map(Whole));
    TranscriptPolicy {
        idle_compact_days: idle,
        deleted_compact_days: compact,
        deleted_erase_days: erase,
        images_erase_days: images,
    }
}

fn days(words: &Words, days: u32) -> String {
    let is_one = days == 1 || words.french && days == 0;
    let day = if words.french { "jour" } else { "day" };
    format!("{days} {day}{}", if is_one { "" } else { "s" })
}

/// What becomes of a conversation, in the order in which it happens. What comes once it is erased does not.
fn life(words: &Words, policy: &TranscriptPolicy) -> Vec<(String, Text)> {
    let erase = policy.deleted_erase_days.map(|days| days.0);
    let before =
        |days: Option<Whole<0, 3650>>| days.map(|days| days.0).filter(|days| erase.is_none_or(|erase| *days < erase));
    let steps =
        [(before(policy.deleted_compact_days), COMPACTED), (before(policy.images_erase_days), IMAGES), (erase, ERASED)];
    let mut steps: Vec<_> = steps.into_iter().filter_map(|(at, what)| Some((at?, what))).collect();
    steps.sort_by_key(|(at, _)| *at);
    let last = if steps.is_empty() { WHOLE } else { KEPT };
    let quiet = policy.idle_compact_days.map(|at| (words.fill(QUIET, days(words, at.0)), STILL_OPEN));
    let deleted = steps.into_iter().map(|(at, what)| match at {
        0 => (words.say(AT_ONCE).into(), what),
        at => (words.fill(DELETED, days(words, at)), what),
    });
    let last = erase.is_none().then(|| (words.say(AFTER).into(), last));
    quiet.into_iter().chain(deleted).chain(last).collect()
}

/// Asks what it would free, once the days are written.
fn ask(form: &mut Form, mine: &mut Hand, policy: TranscriptPolicy) {
    let runs = form.view.store.facts.known::<Read>().is_some_and(|now| now.running);
    // What is left to free is another once a pass ended.
    if std::mem::replace(&mut mine.ran, runs) && !runs {
        mine.asked = None;
    }
    if !form.view.store.connected || mine.wrong || mine.asked.is_some_and(|(_, asked)| asked == policy) {
        return;
    }
    let left = PAUSE - (form.ui.input(|input| input.time) - mine.changed);
    if mine.changed > 0.0 && left > 0.0 {
        form.ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
        return;
    }
    let mark = Mark::next();
    mine.asked = Some((mark, policy));
    form.orders.push(Order::learn_to::<Preview>(mark, PreviewParams { policy }));
}

/// What it frees, how the last pass went, and the way to have it.
fn gain(
    form: &mut Form,
    mine: &Hand,
    (saved, policy, custom): (Option<&TranscriptStorage>, TranscriptPolicy, TranscriptPolicy),
    forecast: Option<Result<&Forecast, &str>>,
) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let is_of_it = mine.asked.is_some_and(|(_, asked)| asked == policy);
    let forecast = forecast.filter(|_| is_of_it);
    let (said, under) = match forecast {
        Some(Ok(now)) => {
            let freed = now.freed_bytes;
            let said = if freed > 0 { words.fill(FREES, words.weight(freed)) } else { words.say(NOTHING).into() };
            (said, words.fill(COUNTS, now.compact.threads).replace("{erase}", &now.erase.threads.to_string()))
        }
        Some(Err(why)) => return form.note(why, theme.danger),
        None => (words.say(MEASURING).into(), String::new()),
    };
    let erases = forecast.and_then(Result::ok).map_or(0, |now| now.erase.threads);
    let does = if erases > 0 { words.fill(ERASES, erases) } else { words.say(APPLY).into() };
    let mode = mine.mode.or(saved.map(|saved| saved.mode)).unwrap_or(Mode::Custom);
    let is_new = mine.mode.is_some() || mode == Mode::Custom && mine.custom.is_some();
    let rect = form.told(&said, "", &under, crate::form::button_wide(form.view.set, &does));
    if is_new {
        let may = forecast.is_some() && !mine.wrong;
        let look = Look::Primary;
        let set = form.view.set;
        let goes =
            form.ui.add_enabled_ui(may, |ui| crate::form::button(ui, set, rect, (words.say(TITLE), &does), look));
        if goes.inner {
            let kept = saved.and_then(|saved| saved.custom);
            let custom = if mode == Mode::Custom { Some(custom) } else { kept };
            put(form, &TranscriptStorage { mode, custom, unlinked: saved.is_some_and(|saved| saved.unlinked) });
        }
    }
    progress(form);
}

fn progress(form: &mut Form) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let Some(now) = form.view.store.facts.known::<Read>() else { return };
    let freed = words.weight(now.freed_bytes);
    if now.running {
        let said = words.fill(RUNNING, now.remaining).replace("{size}", &freed);
        form.remark(&said, theme.muted);
    } else if let Some(why) = &now.last_error {
        form.remark(&words.fill(STOPPED, why), theme.danger);
    } else if now.finished_at.is_some() && now.freed_bytes > 0 {
        form.remark(&words.fill(FINISHED, freed), theme.muted);
    }
}

/// The files that no conversation names, which a person can have packed now.
fn unlinked(form: &mut Form, forecast: Option<&Forecast>) {
    let words = form.view.set.words;
    let Some(all) = forecast.map(|now| now.unlinked).filter(|all| all.sessions > 0) else { return };
    let runs = form.view.store.facts.known::<Read>().is_some_and(|now| now.running);
    let said = words.fill(UNLINKED, words.weight(all.bytes)).replace("{count}", &all.sessions.to_string());
    form.part("unlinked", !runs, |form| {
        form.about(words.say(UNLINKED_TIP));
        if form.button(&said, "", words.say(PACK), Look::Outline) {
            form.orders.push(Order::ask::<CompactUnlinked>(UnlinkedParams { days: Some(7) }, |now| {
                News::Learned(Fact::of::<Read>(Ok(now)))
            }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_once_it_is_erased_is_not_said() {
        let words = Words::of("en");
        let said = |mode| -> Vec<_> {
            let life = life(words, &policy(mode, TranscriptPolicy::default()));
            life.into_iter().map(|(when, what)| format!("{when}: {}", words.say(what))).collect()
        };
        assert_eq!(
            said(Mode::Delete),
            ["Once deleted: Compacted", "Deleted for 7 days: Erased"],
            "its images went with it"
        );
        assert_eq!(said(Mode::Storage)[0], "Quiet for 30 days: Compacted, still open");
        assert_eq!(said(Mode::Classic).last().map(String::as_str), Some("After that: Kept for audits"));
        assert_eq!(said(Mode::Custom), ["After that: Kept whole"]);
    }

    #[test]
    fn one_session_is_one() {
        let said = |sessions| always(Words::of("en"), Some(Automatic { sessions, freed_bytes: 9 }));
        assert!(said(1).ends_with("(1 session).") && said(2).ends_with("(2 sessions)."), "{}", said(1));
    }
}
