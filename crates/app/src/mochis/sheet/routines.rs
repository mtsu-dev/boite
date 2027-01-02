//! What a mochi does by itself, and when: a line for each, and the form of the one that is being written.

mod plan;
mod times;

pub use plan::{NEXT, Plan, zone};

use super::{Here, beside, rules::MORNING};
use crate::{
    app::Order,
    form::{Form, button, button_wide, sure_button, sure_wide},
    sheet::{Look, icon_button},
    texts::{DONE, EDIT, PAUSE, PAUSED, REMOVE, RESUME, ROUTINES, Text},
    theme::{CONTROL_HEAD, icon},
    times::quantieme,
    words::Words,
};
use api::{
    RoutineId,
    mochis::{Snapshot, Standing, State},
    routines::{Builtin, Outcome, Remove, Routine, RoutineParams, Run, RunParams, Save, SaveParams, Schedule},
};
use chrono::NaiveTime;
use egui::{Id, Rect, Role, Sense, Vec2, WidgetInfo};
use serde_json::json;

const HINT: Text = Text(
    "It wakes on its own for these, even with this window closed. One still running is never started twice.",
    "Il se réveille seul pour celles-ci, même cette fenêtre fermée. Une routine encore en cours n'est jamais relancée.",
);
pub const NONE: Text = Text("No routine yet.", "Aucune routine pour l'instant.");
pub const ADD: Text = Text("Add a routine", "Ajouter une routine");
pub const RUN: Text = Text("Run now", "Lancer maintenant");
const RUN_BUSY: Text =
    Text("It is at work: run it again once its turn ends", "Il travaille\u{a0}: relancez-la quand son tour est fini");
pub const CHECKED: Text = Text(
    "Wakes only when its check finds something new: {}",
    "Ne se réveille que si sa vérification trouve du nouveau\u{a0}: {}",
);
pub const WEEK: [(Text, Text); 7] = [
    (Text("Sunday", "dimanche"), Text("Sun", "dim")),
    (Text("Monday", "lundi"), Text("Mon", "lun")),
    (Text("Tuesday", "mardi"), Text("Tue", "mar")),
    (Text("Wednesday", "mercredi"), Text("Wed", "mer")),
    (Text("Thursday", "jeudi"), Text("Thu", "jeu")),
    (Text("Friday", "vendredi"), Text("Fri", "ven")),
    (Text("Saturday", "samedi"), Text("Sat", "sam")),
];
pub const MONTHS: [Text; 12] = [
    Text("January", "janvier"),
    Text("February", "février"),
    Text("March", "mars"),
    Text("April", "avril"),
    Text("May", "mai"),
    Text("June", "juin"),
    Text("July", "juillet"),
    Text("August", "août"),
    Text("September", "septembre"),
    Text("October", "octobre"),
    Text("November", "novembre"),
    Text("December", "décembre"),
];

/// Its name. The brief of the morning keeps that of the core until its person gives it another.
pub fn title<'a>(words: &Words, routine: &'a Routine) -> &'a str {
    let is_own = routine.builtin == Some(Builtin::Morning) && routine.name == MORNING.0;
    if is_own { words.say(MORNING) } else { &routine.name }
}

/// When it runs, as a person says it.
pub fn describe(words: &Words, schedule: &Schedule) -> String {
    match schedule {
        Schedule::Once { at } => {
            words.either(format!("Once, {}", words.due(*at)), format!("Une fois, {}", words.due(*at)))
        }
        Schedule::Interval { every_minutes: 60 } => words.either("Every hour".into(), "Toutes les heures".into()),
        Schedule::Interval { every_minutes: 1440 } => words.either("Every day".into(), "Tous les jours".into()),
        Schedule::Interval { every_minutes } if every_minutes % 1440 == 0 => words
            .either(format!("Every {} days", every_minutes / 1440), format!("Tous les {} jours", every_minutes / 1440)),
        Schedule::Interval { every_minutes } if every_minutes % 60 == 0 => words
            .either(format!("Every {} hours", every_minutes / 60), format!("Toutes les {} heures", every_minutes / 60)),
        Schedule::Interval { every_minutes: n } => {
            words.either(format!("Every {n} minutes"), format!("Toutes les {n} minutes"))
        }
        Schedule::Daily { time, days: None, .. } => {
            let time = hour(words, time);
            words.either(format!("Every day at {time}"), format!("Tous les jours à {time}"))
        }
        Schedule::Daily { time, days: Some(days), .. } => on_days(words, time, days),
        Schedule::Monthly { day, time, .. } => {
            let time = hour(words, time);
            words.either(
                format!("Every month on day {day} at {time}"),
                format!("Le {} de chaque mois à {time}", quantieme((*day).into())),
            )
        }
        Schedule::Yearly { month, day, time, .. } => {
            let (month, time) =
                (MONTHS.get(usize::from(*month) - 1).map_or("", |month| words.say(*month)), hour(words, time));
            words.either(
                format!("Every year on {month} {day} at {time}"),
                format!("Le {} {month} de chaque année à {time}", quantieme((*day).into())),
            )
        }
    }
}

fn on_days(words: &Words, time: &str, days: &[u8]) -> String {
    let (mut days, time) = (days.to_vec(), hour(words, time));
    days.sort_unstable();
    match &*days {
        [1, 2, 3, 4, 5] => words.either(format!("Weekdays at {time}"), format!("Du lundi au vendredi à {time}")),
        [0, 6] => words.either(format!("Weekends at {time}"), format!("Le week-end à {time}")),
        days => {
            let names = days.iter().filter_map(|day| WEEK.get(usize::from(*day))).map(|(name, _)| words.say(*name));
            let names = names.collect::<Vec<_>>().join(", ");
            words.either(format!("Every {names} at {time}"), format!("Chaque {names} à {time}"))
        }
    }
}

/// The time of a schedule, on the clock of the person.
fn hour(words: &Words, time: &str) -> String {
    NaiveTime::parse_from_str(time, times::CLOCK).map_or_else(|_| time.into(), |time| words.hour(time))
}

/// What it did last time.
pub fn last(words: &Words, routine: &Routine) -> Option<String> {
    let (at, outcome) = (routine.last_scheduled_at?, routine.last_outcome?);
    let state = words.say(match outcome {
        Outcome::Done => Text("done", "terminé"),
        Outcome::Quiet => Text("nothing to report", "rien à signaler"),
        Outcome::Error => Text("failed", "échec"),
        Outcome::Stopped => Text("stopped", "arrêté"),
        Outcome::Skipped => Text("skipped", "sauté"),
        Outcome::Nothing => Text("nothing new", "rien de nouveau"),
    });
    let when = words.due(at);
    Some(words.either(format!("Last run {when}: {state}"), format!("Dernière exécution {when}\u{a0}: {state}")))
}

/// Where the routine to go to is said.
const GOAL: &str = "routine to see";

/// Goes to one of them, further on the page.
pub fn go_to(form: &Form, routine: RoutineId) {
    form.ui.data_mut(|data| data.insert_temp(Id::unique(GOAL), routine));
}

/// It ran on the only date it had.
fn is_over(routine: &Routine) -> bool {
    matches!(routine.schedule, Schedule::Once { .. })
        && routine.last_scheduled_at.is_some()
        && routine.next_at.is_none()
}

/// When it runs next, or why it does not.
pub fn stands(words: &Words, routine: &Routine) -> String {
    match routine.next_at {
        _ if is_over(routine) => words.say(DONE).into(),
        Some(at) if routine.enabled => words.due(at),
        _ => words.say(PAUSED).into(),
    }
}

/// What can be done with it from where it stands: run it now, unless its mochi is at work, and pause it or let it go
/// on.
pub fn acts(words: &Words, known: &Snapshot, routine: &Routine) -> Vec<(char, &'static str, Option<Order>)> {
    let state = known.status.iter().find(|status| status.agent_id == routine.agent_id).map(|status| status.state);
    let works = matches!(state, Some(State::Working | State::Queued | State::Waiting));
    let run = RunParams { routine_id: routine.id, request_id: api::MochiId::new().to_string() };
    let run = if works { (RUN_BUSY, None) } else { (RUN, Some(Order::tell::<Run>(run))) };
    let mut acts = vec![(icon::PLAY, words.say(run.0), run.1)];
    if !is_over(routine) {
        let value = super::head::fields(json!({ "enabled": !routine.enabled }));
        let (id, expected_revision) = (Some(routine.id), Some(routine.revision));
        let flip = Order::tell::<Save>(SaveParams { id, expected_revision, thread_id: None, value });
        let (mark, name) =
            if routine.enabled { (icon::PAUSE, words.say(PAUSE)) } else { (icon::PLAY, words.say(RESUME)) };
        acts.push((mark, name, Some(flip)));
    }
    acts
}

pub fn show(form: &mut Form, here: &Here, on: Option<RoutineId>, plan: &mut Option<Plan>) {
    let words = form.view.set.words;
    form.card(words.say(ROUTINES), |form| {
        form.note(words.say(HINT), form.view.set.theme.muted);
        // What Boite made is set with the rest of when it writes, or here once a person came for it.
        let own = |one: &&Routine| one.agent_id == here.profile.id && (one.builtin.is_none() || Some(one.id) == on);
        let mut all: Vec<_> = here.known.routines.iter().filter(own).collect();
        all.sort_by_key(|routine| routine.next_at.map_or(i64::MAX, |at| at.0));
        for routine in all {
            if plan.as_ref().is_some_and(|plan| plan.is_of(routine)) {
                plan::show(form, plan);
            } else {
                form.part(routine.id, true, |form| line(form, here, routine, plan));
            }
        }
        if plan.as_ref().is_some_and(Plan::is_new) {
            return plan::show(form, plan);
        }
        let none = !here.known.routines.iter().any(|one| own(&one));
        if form.button(if none { words.say(NONE) } else { "" }, "", words.say(ADD), Look::Outline) {
            *plan = Some(Plan::new(here.profile.id));
        }
    });
}

fn line(form: &mut Form, here: &Here, routine: &Routine, plan: &mut Option<Plan>) {
    let (set, words) = (form.view.set, form.view.set.words);
    let (edit, remove) = (words.say(EDIT), words.say(REMOVE));
    let wide = [button_wide(set, edit), sure_wide(form.ui, set, (title(words, routine), remove))];
    let acts = acts(words, here.known, routine);
    // None of them runs while it is paused itself.
    let stands =
        if here.profile.own.status == Standing::Paused { words.say(PAUSED).into() } else { stands(words, routine) };
    let about = [Some(describe(words, &routine.schedule)), Some(stands), last(words, routine)];
    let about = about.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    // Its name may be the first words of what it does.
    let does = Some(routine.prompt.trim())
        .filter(|prompt| routine.name != times::first_words(prompt) && routine.name != *prompt);
    let check = routine.check.as_ref().map(|check| words.fill(CHECKED, check));
    let under = [does.map(Into::into), check].into_iter().flatten().collect::<Vec<_>>().join("\n");
    let rect =
        form.told(title(words, routine), &about, &under, wide.iter().sum::<f32>() + 16.0 + 34.0 * acts.len() as f32);
    for (nth, (mark, name, order)) in acts.into_iter().enumerate() {
        let center = rect.left_center() + egui::vec2(16.0 + 34.0 * nth as f32, 0.0);
        if icon_button(form.ui, set, center, mark, 15.0, name, order.is_some()) {
            form.orders.extend(order);
        } else if order.is_none() {
            let place = Rect::from_center_size(center, Vec2::splat(CONTROL_HEAD));
            let waits = form.ui.interact(place, form.ui.scope_id().with(name), Sense::hover()).on_hover_text(name);
            waits.widget_info(|| WidgetInfo::labeled(Role::Button, false, name));
        }
    }
    // A card of its page leads here.
    let goal = form.ui.data(|data| data.get_temp::<RoutineId>(Id::unique(GOAL)));
    if goal == Some(routine.id) {
        form.ui.data_mut(|data| data.remove::<RoutineId>(Id::unique(GOAL)));
        form.ui.scroll_to_rect(rect, Some(egui::Align::Center));
    }
    let places = beside(rect, &wide);
    if button(form.ui, set, places[0], (title(words, routine), edit), Look::Bare) {
        *plan = Some(Plan::of(routine));
    }
    if sure_button(form.ui, set, places[1], (title(words, routine), remove)) {
        form.orders.push(Order::tell::<Remove>(RoutineParams { routine_id: routine.id, thread_id: None }));
    }
}
