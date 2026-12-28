//! The list of the incidents: what narrows it, and a line for each that says what it is, who has it and since when.

use super::{
    Hand, INCIDENTS, PRIORITIES, Place, TWICE, ask, boards, meter, new,
    register::{Filter, Stand, is_active, is_urgent, rank, tags},
};
use crate::{
    app::{Order, Seat},
    ask::Ask,
    form::{CONTROL, Field, Form},
    sheet::{Look, press},
    store::Store,
    texts::{AGENTS, ALL_PROJECTS, RETRY, STATUS, Text, YOU},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::incidents::{Incident, IncidentStatus};
use egui::{Id, Key, Pos2, Rect, Sense, pos2, vec2};

const CHOOSE: Text = Text("Choose a project", "Choisir un projet");
const NEW: Text = Text("New incident", "Nouvel incident");
const URGENT: Text = Text("{} urgent", "{} urgents");
const ONE_URGENT: Text = Text("1 urgent", "1 urgent");
const SOME: Text = Text("{} active", "{} actifs");
const ONE: Text = Text("1 active", "1 actif");
const ACTIVE: Text = Text("Active", "Actifs");
const RESOLVED: Text = Text("Resolved", "Résolus");
const ALL: Text = Text("All", "Tous");
const SEARCH: Text = Text("Search: words, !12, p0", "Chercher : mots, !12, p0");
const INCOMPLETE: Text = Text("Some projects could not be loaded", "Certains projets n'ont pas pu être chargés");
const QUIET: Text = Text("Nothing is broken right now", "Rien n'est cassé pour l'instant");
const NONE_OVER: Text = Text("No incident was resolved yet", "Aucun incident n'a encore été résolu");
const GONE: Text = Text("This incident is unavailable.", "Cet incident n'est pas disponible.");
const CLEAR: Text = Text("Clear the filters", "Effacer les filtres");
const BY: Text = Text("Reported by", "Signalé par");
const NO_MATCH: Text = Text("No incident matches", "Aucun incident ne correspond");

const KEYS: Text = Text(
    "j k to move, / to search, Enter to open, Esc to go back",
    "j k pour se déplacer, / pour chercher, Entrée pour ouvrir, Échap pour revenir",
);

const TAGS: usize = 6;
const ROW: f32 = 60.0;
/// The tabs and the search share a line where each has this, and stand one over the other elsewhere.
const HALF: f32 = 280.0;

/// The status of one, as its sign and its word.
pub fn status(status: IncidentStatus) -> (char, Text) {
    match status {
        IncidentStatus::Open => (icon::CIRCLE, Text("Open", "Ouvert")),
        IncidentStatus::InProgress => (icon::CIRCLE_DOT, Text("In progress", "En cours")),
        IncidentStatus::Resolved => (icon::CIRCLE_CHECK, Text("Resolved", "Résolu")),
    }
}

pub fn show(form: &mut Form, hand: &mut Hand, beside: bool) {
    let (theme, words, boards) = (form.view.set.theme, form.view.set.words, boards(form.view.machines));
    let filter = hand.filter.clone();
    let found = boards.iter().flat_map(|(seat, store)| store.incidents.found(*seat, &filter).map(|one| (*seat, one)));
    let kept: Vec<_> = found.collect();
    let active = kept.iter().filter(|(_, incident)| is_active(incident)).count();
    let urgent = kept.iter().filter(|(_, incident)| is_urgent(incident)).count();
    head(form, hand, (!beside).then_some((active, urgent)));
    if let Some(id) = hand.twice {
        form.card("", |form| form.note(&words.fill(TWICE, id), theme.foreground));
    }
    // A link may lead to one that is no longer there, once all that there is was read.
    let gone = hand.open.is_some_and(|(seat, project, id)| {
        let store = boards.iter().find(|(one, _)| *one == seat).map(|(_, store)| store);
        store.is_some_and(|store| {
            let waits = !store.listed || store.incidents.waits([project].into_iter());
            let is_there = store.incidents.all.iter().any(|one| (one.project_id, one.id) == (project, id));
            !waits && store.incidents.is_whole() && !is_there
        })
    });
    if gone {
        form.card("", |form| form.note(words.say(GONE), theme.foreground));
    }
    if boards.iter().any(|(_, store)| !store.incidents.is_whole()) {
        form.card("", |form| {
            if form.does(words.say(INCOMPLETE), "", words.say(RETRY)) {
                for (seat, store) in boards.iter().filter(|(_, store)| !store.incidents.is_whole()) {
                    let refused = store.incidents.refused();
                    form.orders.push(Order::Ask(Ask::by("incidents", move |link| ask(&refused, link))).on(*seat));
                }
            }
        });
    }
    if hand.reports {
        new::show(form, hand);
    }
    tools(form, hand, (active, kept.len() - active));
    chips(form, hand);

    let mut shown: Vec<_> = kept.into_iter().filter(|(_, incident)| hand.filter.shows(incident)).collect();
    shown.sort_by_key(|(_, incident)| rank(incident));
    if shown.is_empty() {
        let ids = |store: &Store| store.projects.iter().map(|project| project.id).collect::<Vec<_>>();
        let waits = boards.iter().any(|(_, store)| !store.listed || store.incidents.waits(ids(store).into_iter()));
        let said = match hand.filter.stand {
            _ if hand.filter.narrows() => NO_MATCH,
            Stand::Resolved => NONE_OVER,
            Stand::Active | Stand::All => QUIET,
        };
        return form.card("", |form| if waits { form.wait() } else { form.note(words.say(said), theme.muted) });
    }
    if hand.open.is_none() {
        moves(form, &shown);
    }
    shown.iter().for_each(|(seat, incident)| row(form, hand, *seat, incident));
    let wide = form.ui.available_width();
    let keys = form.view.set.text(words.say(KEYS), Theme::text(Face::Text, TEXT_META, theme.subtle), wide);
    let place = form.ui.allocate_exact_size(vec2(wide, keys.size().y + 16.0), Sense::hover()).0;
    form.read(place.center() - keys.size() / 2.0, keys, theme.subtle);
}

/// What the keys of the list walk through.
fn row_id((seat, incident): (Seat, &Incident)) -> Id {
    Id::unique(("incident", seat, incident.project_id, incident.id))
}

/// The letters j and k walk through the list, and the arrows begin to: Enter then opens the one they are on.
fn moves(form: &Form, shown: &[(Seat, &Incident)]) {
    let (down, up, starts) = form.ui.input(|input| {
        let pressed = |key| input.modifiers.is_none() && input.key_pressed(key);
        (pressed(Key::J), pressed(Key::K), pressed(Key::ArrowDown) || pressed(Key::ArrowUp))
    });
    let held = form.ui.memory(|memory| memory.focused());
    let at = held.and_then(|id| shown.iter().position(|one| row_id(*one) == id));
    let to = match at {
        Some(at) if down => (at + 1).min(shown.len() - 1),
        Some(at) if up => at.saturating_sub(1),
        None if held.is_none() && (down || up || starts) => 0,
        _ => return,
    };
    form.ui.memory_mut(|memory| memory.request_focus(row_id(shown[to])));
}

/// The title, whose incidents these are, how many need somebody, and the button that reports one more.
fn head(form: &mut Form, hand: &mut Hand, counts: Option<(usize, usize)>) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let projects = projects(form);
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 52.0), Sense::hover()).0;
    let middle = place.top() + CONTROL / 2.0;
    let title = set.line(words.say(INCIDENTS), Theme::text(Face::Title, 20.0, theme.foreground), place.width());
    let mut left = place.left() + title.size().x + 12.0;
    form.read(pos2(place.left(), middle - title.size().y / 2.0), title, theme.foreground);

    let mut right = place.right();
    if !projects.is_empty() && form.end(&mut right, middle, (Some(icon::PLUS), words.say(NEW)), Look::Primary).clicked()
    {
        let project = hand.filter.project.or(projects[0].0.filter(|_| projects.len() == 1));
        (hand.open, hand.twice) = (None, None);
        hand.reports = !hand.reports;
        hand.new.project = project.or(hand.new.project);
    }
    if let Some((active, urgent)) = counts {
        right -= 10.0;
        let said = if active == 1 { words.say(ONE).into() } else { words.fill(SOME, active) };
        form.end_words(&mut right, middle, (None, &said), theme.foreground);
        if urgent > 0 {
            let said = if urgent == 1 { words.say(ONE_URGENT).into() } else { words.fill(URGENT, urgent) };
            form.end_words(&mut right, middle, (None, &said), theme.danger);
        }
    }
    let all: Vec<_> = [(None, words.say(ALL_PROJECTS).into())].into_iter().chain(projects).collect();
    if let Some(project) = form.start_pick(&mut left, middle, words.say(CHOOSE), &all, hand.filter.project) {
        hand.filter.project = project;
        hand.open = None;
    }
}

/// What a project is called here, with its machine when the page has those of several.
fn named(form: &Form, seat: Seat, name: &str) -> String {
    let all = form.view.machines;
    if boards(all).len() > 1 { format!("{name} ({})", all.name(seat)) } else { name.into() }
}

/// The projects by their names, to choose one of.
pub fn projects(form: &Form) -> Vec<(Option<Place>, String)> {
    let all = boards(form.view.machines);
    let all = all.iter().flat_map(|(seat, store)| store.projects.iter().map(|project| (*seat, project)));
    let mut all: Vec<_> =
        all.map(|(seat, project)| (Some((seat, project.id)), named(form, seat, &project.name))).collect();
    all.sort_by_cached_key(|(_, name)| name.to_lowercase());
    all
}

/// The tabs, and the field where a person looks for one.
fn tools(form: &mut Form, hand: &mut Hand, (active, over): (usize, usize)) {
    let words = form.view.set.words;
    let tab = |stand, name, count: usize| (stand, format!("{}  {count}", words.say(name)));
    let all =
        [tab(Stand::Active, ACTIVE, active), tab(Stand::Resolved, RESOLVED, over), tab(Stand::All, ALL, active + over)];
    let name = words.say(SEARCH);
    let wide = form.ui.available_width();
    let is_shared = wide > 2.0 * HALF;
    let tall = if is_shared { CONTROL } else { 2.0 * CONTROL + 8.0 };
    let line = form.ui.allocate_exact_size(vec2(wide, tall), Sense::hover()).0;
    form.ui.add_space(8.0);
    let half = vec2(if is_shared { (wide - 8.0) / 2.0 } else { wide }, CONTROL);
    let (track, place) = (Rect::from_min_size(line.min, half), Rect::from_min_size(line.max - half, half));
    if let Some(stand) = form.tabs_over(track, words.say(STATUS), &all, hand.filter.stand) {
        (hand.filter.stand, hand.open) = (stand, None);
    }
    // A slash goes to the search, unless it is typed somewhere.
    let slash = form.ui.input(|input| input.key_pressed(Key::Slash));
    if slash && form.ui.memory(|memory| memory.focused().is_none()) {
        form.take(name);
    }
    let written =
        form.write(place, name, &hand.filter.words, Field { hint: name, sign: Some(icon::SEARCH), ..Field::default() });
    if let Some(words) = written.or_else(|| form.held(name).map(Into::into)) {
        hand.filter.words = words;
    }
}

/// What narrows the list: a priority, who reported it, a tag that is used often.
fn chips(form: &mut Form, hand: &mut Hand) {
    let (words, boards) = (form.view.set.words, boards(form.view.machines));
    let filter = &mut hand.filter;
    let project = filter.project;
    let here = boards.iter().flat_map(|(seat, store)| store.incidents.all.iter().map(|one| (*seat, one)));
    let here = here.filter(|(seat, one)| project.is_none_or(|place| place == (*seat, one.project_id)));
    form.row(|form| {
        for (priority, name, about) in PRIORITIES {
            let on = filter.priority == Some(priority);
            if form.pill(name, on).on_hover_text(words.say(about)).clicked() {
                filter.priority = (!on).then_some(priority);
            }
        }
        form.ui.add_space(6.0);
        for (agents, name) in [(false, YOU), (true, AGENTS)] {
            let on = filter.by_agents == Some(agents);
            if form.pill(words.say(name), on).on_hover_text(words.say(BY)).clicked() {
                filter.by_agents = (!on).then_some(agents);
            }
        }
        for tag in tags(here.map(|(_, one)| one), TAGS) {
            let on = filter.tag.as_deref() == Some(tag);
            if form.pill(tag, on).clicked() {
                filter.tag = (!on).then(|| tag.into());
            }
        }
        // The tab and the project stay: they say where one looks, not what one looks for.
        if filter.narrows() && form.pill(words.say(CLEAR), false).clicked() {
            *filter = Filter { stand: filter.stand, project, ..Filter::default() };
        }
    });
    form.ui.add_space(12.0);
}

fn row(form: &mut Form, hand: &mut Hand, seat: Seat, incident: &Incident) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    // Nothing parts two lines but the ground of the one under the pointer.
    let ground = form.ui.allocate_exact_size(vec2(form.ui.available_width(), ROW + 2.0), Sense::hover()).0;
    let ground = ground.with_max_y(ground.bottom() - 2.0);
    let rect = ground.shrink2(vec2(8.0, 0.0));
    let id = row_id((seat, incident));
    if !form.is_near(rect) && !form.ui.memory(|memory| memory.has_focus(id)) {
        return;
    }
    let key = (seat, incident.project_id, incident.id);
    let (sign, stand) = status(incident.status);
    let number = format!("!{}", incident.id);
    if hand.open == Some(key) {
        form.ui.painter().rect_filled(ground, 8, theme.accent_soft);
    }
    let name = format!("{number} {}", incident.title);
    let pressed = press(form.ui, id, ground, &name, Look::Bare, theme);
    form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(words.say(stand)));
    if pressed.clicked() {
        (hand.open, hand.reports, hand.twice) = (Some(key), false, None);
        // Escape goes back from what it opened, and not from the line.
        pressed.surrender_focus();
    }
    let over = !is_active(incident);
    let ink = match incident.status {
        IncidentStatus::Open => theme.muted,
        IncidentStatus::InProgress => theme.accent_text,
        IncidentStatus::Resolved => theme.success,
    };
    let (top, below) = (rect.center().y - 11.0, rect.center().y + 11.0);
    let painter = form.ui.painter().clone();
    let sign = set.icon(sign, 14.0, ink);
    painter.galley(pos2(rect.left(), top - sign.size().y / 2.0), sign, ink);
    let meta = |text: &str, wide: f32| set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), wide);

    meter(form, incident, pos2(rect.right(), top));
    let ago = meta(&words.ago(incident.resolved_at.unwrap_or(incident.updated_at)), 120.0);
    let right = rect.right() - ago.size().x;
    painter.galley(pos2(right, below - ago.size().y / 2.0), ago, theme.muted);

    let left = rect.left() + 24.0;
    let number = set.line(&number, Theme::text(Face::Mono, TEXT_META, theme.muted), 80.0);
    let after = left + number.size().x + 8.0;
    painter.galley(pos2(left, top - number.size().y / 2.0), number, theme.muted);
    let ink = if over { theme.muted } else { theme.foreground };
    let title = set.line(&incident.title, Theme::text(Face::Text, TEXT_BODY, ink), rect.right() - 30.0 - after);
    painter.galley(pos2(after, top - title.size().y / 2.0), title, ink);

    let project = form.view.machines.store(seat).and_then(|store| store.project(incident.project_id));
    let project = project.filter(|_| hand.filter.project.is_none()).map(|project| named(form, seat, &project.name));
    let resolved = incident.resolution.as_ref().map(|resolution| &resolution.by);
    let who = &resolved.or(incident.assignee.as_ref()).unwrap_or(&incident.reporter).label;
    let times = (incident.reports > 1).then(|| format!("\u{d7}{}", incident.reports));
    let tags = incident.tags.iter().take(3).map(|tag| (&**tag, true));
    let after = [&**who, &*incident.machine].into_iter().chain(times.as_deref());
    let all =
        project.as_deref().map(|name| (name, false)).into_iter().chain(tags).chain(after.map(|word| (word, false)));
    pieces(form, all, pos2(left, below), right - 16.0);
}

/// Words one after the other, those of a tag on a ground of their own.
pub fn pieces<'a>(form: &Form, all: impl Iterator<Item = (&'a str, bool)>, from: Pos2, right: f32) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let mut left = from.x;
    for (word, is_tag) in all {
        let pad = if is_tag { 6.0 } else { 0.0 };
        let wide = right - left - 2.0 * pad;
        if word.is_empty() || wide < 24.0 {
            continue;
        }
        let word = set.line(word, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
        let ground = Rect::from_min_size(pos2(left, from.y - 9.0), vec2(word.size().x + 2.0 * pad, 18.0));
        if is_tag {
            form.ui.painter().rect_filled(ground, 5, theme.hover);
        }
        form.ui.painter().galley(pos2(left + pad, from.y - word.size().y / 2.0), word, theme.muted);
        left = ground.right() + 8.0;
    }
}
