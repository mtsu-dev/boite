//! What a mochi does by itself, and when: a line for each, and the form of the one that is being written.

mod plan;

pub use plan::{Plan, zone};

use super::{Here, beside, rules::MORNING};
use crate::{
    app::Order,
    form::{Form, button, button_wide, sure_button, sure_wide},
    sheet::{Look, icon_button},
    texts::Text,
    theme::icon,
    times::local,
    words::Words,
};
use api::{
    Time,
    routines::{Builtin, Outcome, Remove, Routine, RoutineParams, Run, RunParams, Save, SaveParams, Schedule},
};
use serde_json::json;

const ROUTINES: Text = Text("Routines", "Routines");
const HINT: Text = Text(
    "It wakes on its own for these, even with this window closed. One still running is never started twice.",
    "Il se réveille seul pour celles-ci, même cette fenêtre fermée. Une routine encore en cours n'est jamais relancée.",
);
pub const NONE: Text = Text("No routine yet.", "Aucune routine pour l'instant.");
pub const ADD: Text = Text("Add a routine", "Ajouter une routine");
pub const RUN: Text = Text("Run now", "Lancer maintenant");
pub const EDIT: Text = Text("Edit", "Modifier");
const REMOVE: Text = Text("Remove", "Supprimer");
const CHECKED: Text =
    Text("Wakes only when its check finds something new", "Ne se réveille que si sa vérification trouve du nouveau");
const PAUSED: Text = Text("Paused", "En pause");
const OVER: Text = Text("Done", "Terminé");
const WEEK: [(Text, Text); 7] = [
    (Text("Sunday", "dimanche"), Text("Sun", "dim")),
    (Text("Monday", "lundi"), Text("Mon", "lun")),
    (Text("Tuesday", "mardi"), Text("Tue", "mar")),
    (Text("Wednesday", "mercredi"), Text("Wed", "mer")),
    (Text("Thursday", "jeudi"), Text("Thu", "jeu")),
    (Text("Friday", "vendredi"), Text("Fri", "ven")),
    (Text("Saturday", "samedi"), Text("Sat", "sam")),
];
const MONTHS: [Text; 12] = [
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
            words.either(format!("Once, {}", when(words, *at)), format!("Une fois, {}", when(words, *at)))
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
            words.either(format!("Every day at {time}"), format!("Tous les jours à {time}"))
        }
        Schedule::Daily { time, days: Some(days), .. } => on_days(words, time, days),
        Schedule::Monthly { day, time, .. } => {
            words.either(format!("Every month on day {day} at {time}"), format!("Le {day} de chaque mois à {time}"))
        }
        Schedule::Yearly { month, day, time, .. } => {
            let month = MONTHS.get(usize::from(*month) - 1).map_or("", |month| words.say(*month));
            words.either(
                format!("Every year on {month} {day} at {time}"),
                format!("Le {day} {month} de chaque année à {time}"),
            )
        }
    }
}

fn on_days(words: &Words, time: &str, days: &[u8]) -> String {
    let mut days = days.to_vec();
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

/// A time to come, with its date when the name of its day does not say which.
fn when(words: &Words, at: Time) -> String {
    let is_near = at.0 - Time::now().0 < 6 * 24 * 3_600_000;
    if is_near { words.moment(at) } else { format!("{}, {}", words.date(local(at)), local(at).format("%H:%M")) }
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
    let when = words.moment(at);
    Some(words.either(format!("Last run {when}: {state}"), format!("Dernière exécution {when}\u{a0}: {state}")))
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
        _ if is_over(routine) => words.say(OVER).into(),
        Some(at) if routine.enabled => when(words, at),
        _ => words.say(PAUSED).into(),
    }
}

/// What can be done with it from where it stands: run it now, and pause it or let it go on.
pub fn acts(words: &Words, routine: &Routine) -> Vec<(char, &'static str, Order)> {
    let run = RunParams { routine_id: routine.id, request_id: api::MochiId::new().to_string() };
    let mut acts = vec![(icon::PLAY, words.say(RUN), Order::tell::<Run>(run))];
    if !is_over(routine) {
        let value = super::head::fields(json!({ "enabled": !routine.enabled }));
        let (id, expected_revision) = (Some(routine.id), Some(routine.revision));
        let flip = Order::tell::<Save>(SaveParams { id, expected_revision, thread_id: None, value });
        let (mark, name) = if routine.enabled { (icon::MOON, words.pause()) } else { (icon::AGAIN, words.go_on()) };
        acts.push((mark, name, flip));
    }
    acts
}

pub fn show(form: &mut Form, here: &Here, plan: &mut Option<Plan>) {
    let words = form.view.set.words;
    form.card(words.say(ROUTINES), |form| {
        form.note(words.say(HINT), form.view.set.theme.muted);
        let own = |one: &&Routine| one.agent_id == here.profile.id && one.builtin.is_none();
        for routine in here.known.routines.iter().filter(own) {
            if plan.as_ref().is_some_and(|plan| plan.is_of(routine)) {
                plan::show(form, plan);
            } else {
                form.part(routine.id, true, |form| line(form, routine, plan));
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

fn line(form: &mut Form, routine: &Routine, plan: &mut Option<Plan>) {
    let (set, words) = (form.view.set, form.view.set.words);
    let (edit, remove) = (words.say(EDIT), words.say(REMOVE));
    let wide = [button_wide(set, edit), sure_wide(form.ui, set, (title(words, routine), remove))];
    let acts = acts(words, routine);
    let about = [Some(describe(words, &routine.schedule)), Some(stands(words, routine)), last(words, routine)];
    let about = about.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let under = if routine.check.is_some() { words.say(CHECKED) } else { "" };
    let rect =
        form.told(title(words, routine), &about, under, wide.iter().sum::<f32>() + 16.0 + 34.0 * acts.len() as f32);
    for (nth, (mark, name, order)) in acts.into_iter().enumerate() {
        let center = rect.left_center() + egui::vec2(16.0 + 34.0 * nth as f32, 0.0);
        if icon_button(form.ui, set, center, mark, 15.0, name, true) {
            form.orders.push(order);
        }
    }
    let places = beside(rect, &wide);
    if button(form.ui, set, places[0], (title(words, routine), edit), Look::Bare) {
        *plan = Some(Plan::of(routine));
    }
    if sure_button(form.ui, set, places[1], (title(words, routine), remove)) {
        form.orders.push(Order::tell::<Remove>(RoutineParams { routine_id: routine.id, thread_id: None }));
    }
}
