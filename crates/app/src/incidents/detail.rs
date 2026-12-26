//! One incident, whole: what it is, who has it, what there is to do about it and all that happened to it.

use super::{
    Hand, PRIORITIES, Why,
    list::{pieces, status},
    meter, of,
    register::is_active,
};
use crate::{
    app::{Order, Shown},
    form::{CONTROL, Field, Form, TEXT_HEAD},
    sheet::Look,
    texts::{CANCEL, HISTORY, REOPEN, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::incidents::{
    Action, Entry, Incident, IncidentStatus, LONGEST_NOTE, Oneself, SHORTEST_RESOLUTION, Update, UpdateParams,
};
use egui::{Color32, Sense, vec2};

const TO_LIST: Text = Text("Back to the list", "Revenir à la liste");
const REPORTED: Text = Text("Reported by {}", "Signalé par {}");
const TAKEN: Text = Text("Taken by {}", "Pris par {}");
const RESOLVED: Text = Text("Resolved by {}", "Résolu par {}");
const ON: Text = Text("On {}", "Sur {}");
const TIMES: Text = Text("Reported {} times", "Signalé {} fois");
const IN: Text = Text("Project {}", "Projet {}");
const FROM: Text = Text("Open the conversation it came from", "Ouvrir la conversation d'origine");
const NO_BODY: Text = Text("No description", "Aucune description");
const RESOLUTION: Text = Text("Resolution", "Résolution");
const TAKE: Text = Text("Take it", "Le prendre");
const LEAVE: Text = Text("Let it go", "Le laisser");
const RESOLVE: Text = Text("Resolve", "Résoudre");
const HOW: Text = Text("How was it fixed?", "Comment a-t-il été corrigé\u{a0}?");
const WHY: Text = Text("Why does it come back?", "Pourquoi revient-il\u{a0}?");
const SHORT: Text = Text("At least {} characters", "Au moins {} caractères");
const MARK: Text = Text("Mark resolved", "Marquer résolu");
const REOPEN_IT: Text = Text("Reopen it", "Le rouvrir");

pub fn show(form: &mut Form, hand: &mut Hand, incident: &Incident, beside: bool) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    if !beside {
        let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 44.0), Sense::hover()).0;
        let mut left = place.left() - 10.0;
        let what = (Some(icon::ARROW_LEFT), words.say(TO_LIST));
        if form.start(&mut left, place.top() + CONTROL / 2.0, what, Look::Bare).clicked() {
            hand.asks.remove(&(incident.project_id, incident.id));
            hand.open = None;
        }
    }
    about(form, incident);
    let body = incident.body.trim();
    let ink = if body.is_empty() { theme.muted } else { theme.foreground };
    prose(form, if body.is_empty() { words.say(NO_BODY) } else { body }, ink);
    if let Some(resolution) = &incident.resolution {
        let by = words.fill(RESOLVED, &resolution.by.label);
        form.card(words.say(RESOLUTION), |form| {
            form.note(&resolution.text, theme.foreground);
            form.remark(&format!("{by}   {}", words.ago(resolution.at)), theme.muted);
        });
    }
    // What was asked for is done.
    let is_over = !is_active(incident);
    let key = (incident.project_id, incident.id);
    hand.asks.retain(|of, why| *of != key || matches!(why, Why::Resolve(_)) != is_over);
    match hand.asks.get_mut(&key) {
        Some(why) => {
            if why_so(form, incident, why) {
                hand.asks.remove(&key);
            }
        }
        None => hand.asks.extend(deeds(form, incident).map(|why| (key, why))),
    }
    form.card(words.say(HISTORY), |form| {
        incident.history.iter().rev().for_each(|entry| past(form, incident, entry));
    });
}

/// Its number, its state, its title, and who is about it.
fn about(form: &mut Form, incident: &Incident) {
    let (set, theme, words, store) = (form.view.set, form.view.set.theme, form.view.set.words, form.view.store);
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 30.0), Sense::hover()).0;
    let middle = place.top() + CONTROL / 2.0 - 6.0;
    let (sign, stand) = status(incident.status);
    let ink = match incident.status {
        IncidentStatus::Resolved => theme.success,
        IncidentStatus::Open | IncidentStatus::InProgress => theme.foreground,
    };
    let number = set.line(format!("!{}", incident.id), Theme::text(Face::Mono, TEXT_META, theme.muted), 90.0);
    let mut left = place.left() + number.size().x + 12.0;
    form.read(egui::pos2(place.left(), middle - number.size().y / 2.0), number, theme.muted);
    let sign = set.icon(sign, 14.0, ink);
    form.ui.painter().galley(egui::pos2(left, middle - sign.size().y / 2.0), sign, ink);
    let said = set.line(words.say(stand), Theme::text(Face::Medium, TEXT_META, ink), 200.0);
    left += 20.0;
    let after = left + said.size().x + 34.0;
    form.read(egui::pos2(left, middle - said.size().y / 2.0), said, ink);
    meter(form, incident, egui::pos2(after, middle));
    let named = PRIORITIES.iter().find(|(priority, ..)| *priority == incident.priority);
    let named = set.line(named.map_or("", |(.., name)| words.say(*name)), meta(theme.muted), 260.0);
    form.ui.painter().galley(egui::pos2(after + 8.0, middle - named.size().y / 2.0), named, theme.muted);

    let title = Theme::text(Face::Title, 20.0, theme.foreground);
    said_in(form, set.text(&incident.title, title, form.ui.available_width()), theme.foreground, 6.0);
    if !incident.tags.is_empty() {
        let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 26.0), Sense::hover()).0;
        let tags = incident.tags.iter().map(|tag| (&**tag, true));
        pieces(form, tags, egui::pos2(place.left(), place.top() + 9.0), place.right());
    }
    let taken = incident.assignee.as_ref().filter(|_| is_active(incident));
    let people = [
        Some(words.fill(REPORTED, &incident.reporter.label)),
        taken.map(|actor| words.fill(TAKEN, &actor.label)),
        (!incident.machine.is_empty()).then(|| words.fill(ON, &incident.machine)),
        (incident.reports > 1).then(|| words.fill(TIMES, incident.reports)),
        store.project(incident.project_id).map(|project| words.fill(IN, &project.name)),
    ];
    let people = people.into_iter().flatten().collect::<Vec<_>>().join("   ");
    said_in(form, set.text(people, meta(theme.muted), form.ui.available_width()), theme.muted, 10.0);
    // It may have been taken away since.
    if let Some(thread) = incident.thread_id.filter(|thread| store.thread(*thread).is_some()) {
        let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 40.0), Sense::hover()).0;
        let mut left = place.left() - 10.0;
        let what = (Some(icon::LETTER), words.say(FROM));
        if form.start(&mut left, place.top() + 14.0, what, Look::Bare).clicked() {
            form.orders.push(Order::Show(Shown::Thread(thread)));
        }
    }
}

fn meta(ink: Color32) -> egui::TextFormat {
    Theme::text(Face::Text, TEXT_META, ink)
}

/// Words of the page itself, and the air under them.
fn said_in(form: &mut Form, text: std::sync::Arc<egui::Galley>, ink: Color32, under: f32) {
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), text.size().y + under), Sense::hover()).0;
    form.read(place.min, text, ink);
}

fn prose(form: &mut Form, text: &str, ink: Color32) {
    let text = form.view.set.text(text, Theme::text(Face::Text, TEXT_HEAD, ink), form.ui.available_width());
    said_in(form, text, ink, 20.0);
}

fn change(form: &mut Form, incident: &Incident, what: UpdateParams) {
    let params = UpdateParams { scope: of(incident.project_id), incident_id: incident.id, ..what };
    form.orders.push(Order::tell::<Update>(params));
}

/// The buttons of its state. Gives what the person has to say first.
fn deeds(form: &mut Form, incident: &Incident) -> Option<Why> {
    let words = form.view.set.words;
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 52.0), Sense::hover()).0;
    let (mut left, middle) = (place.left(), place.top() + CONTROL / 2.0);
    if !is_active(incident) {
        let pressed = form.start(&mut left, middle, (Some(icon::REFRESH), words.say(REOPEN)), Look::Outline).clicked();
        return pressed.then(|| Why::Reopen(String::new()));
    }
    let (name, assign) = match incident.status {
        IncidentStatus::Open => (TAKE, Some(Oneself::Itself)),
        IncidentStatus::InProgress | IncidentStatus::Resolved => (LEAVE, None),
    };
    if form.start(&mut left, middle, (None, words.say(name)), Look::Outline).clicked() {
        change(form, incident, UpdateParams { assign: Some(assign), ..UpdateParams::default() });
    }
    left += 4.0;
    let resolves = form.start(&mut left, middle, (None, words.say(RESOLVE)), Look::Primary).clicked();
    resolves.then(|| Why::Resolve(String::new()))
}

/// Where the person says how it was fixed, or why it is back. Says whether they gave up.
fn why_so(form: &mut Form, incident: &Incident, why: &mut Why) -> bool {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    let (name, does, least) = match why {
        Why::Resolve(_) => (HOW, MARK, SHORTEST_RESOLUTION),
        Why::Reopen(_) => (WHY, REOPEN_IT, 1),
    };
    let mut leaves = false;
    form.card("", |form| {
        let (Why::Resolve(text) | Why::Reopen(text)) = &mut *why;
        let tall = Field { wide: f32::INFINITY, tall: true, ..Field::default() };
        crate::pages::mcp::typed(form, words.say(name), "", text, tall);
        let long = text.trim().chars().count();
        let rect = form.more(48.0);
        let (mut right, middle) = (rect.right(), rect.center().y - 4.0);
        form.part("why", (least..=LONGEST_NOTE).contains(&long), |form| {
            if form.end(&mut right, middle, (None, words.say(does)), Look::Primary).clicked() {
                let said = Some(text.trim().to_string());
                let what = match least {
                    1 => UpdateParams { status: Some(IncidentStatus::Open), note: said, ..UpdateParams::default() },
                    _ => UpdateParams {
                        status: Some(IncidentStatus::Resolved),
                        resolution: said,
                        ..UpdateParams::default()
                    },
                };
                change(form, incident, what);
            }
        });
        leaves = form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked();
        if long < least && least > 1 {
            let short = words.fill(SHORT, least);
            let short = form.view.set.line(short, meta(theme.muted), 260.0);
            form.read(egui::pos2(rect.left(), middle - short.size().y / 2.0), short, theme.muted);
        }
    });
    leaves
}

/// A line of its history: who did what, and what they wrote about it.
fn past(form: &mut Form, incident: &Incident, entry: &Entry) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    let to = entry.to.as_deref().unwrap_or_default();
    let to = [IncidentStatus::Open, IncidentStatus::InProgress, IncidentStatus::Resolved]
        .into_iter()
        .find(|known| known.word() == to)
        .map_or(to, |known| words.say(status(known).1));
    let did = words.say(match entry.action {
        Action::Created => Text("{} reported it", "{} l'a signalé"),
        Action::ReportedAgain => Text("{} reported it again", "{} l'a signalé de nouveau"),
        Action::Edited => Text("{} edited it", "{} l'a modifié"),
        Action::Priority => Text("{} set the priority <to>", "{} a mis la priorité <to>"),
        Action::Tags => Text("{} changed the tags", "{} a changé les étiquettes"),
        Action::Assigned => Text("{} took it", "{} l'a pris"),
        Action::Unassigned => Text("{} let it go", "{} l'a laissé"),
        Action::Status => Text("{} set it <to>", "{} l'a passé à <to>"),
        Action::Resolved => Text("{} resolved it", "{} l'a résolu"),
        Action::Reopened => Text("{} reopened it", "{} l'a rouvert"),
        Action::Note => Text("{} added a note", "{} a ajouté une note"),
    });
    let did = did.replace("<to>", to).replace("{}", &entry.actor.label);
    // What it was resolved with is said above.
    let is_said = entry.action == Action::Resolved
        && incident.resolution.as_ref().is_some_and(|resolution| resolution.at == entry.at);
    let note = entry.note.as_deref().filter(|_| !is_said).unwrap_or_default();
    form.outcome(&did, note, (&words.ago(entry.at), theme.muted));
}
