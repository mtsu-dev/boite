//! What the list folds under one line each, at its end: the conversations that were put off, the projects where nothing
//! goes on, those that were archived. Without its projects, the conversations at work and the archived ones too.

use super::{
    LINE, SMALL, Sidebar,
    anchor::Spot,
    fold::Fold,
    pieces::{GROUP_WORKING, NO_ACTIVE, nothing},
    shelf, toggle,
};
use crate::{
    app::{Order, View},
    order::{Card, Part},
    texts::{ARCHIVED_ONES, Text, WORKING_WORD},
    theme::{Theme, icon},
    times::local,
};
use api::projects::Project;
use egui::{Id, Sense, Ui, vec2};

/// What one of them is called, its sign, and what it gathers when its name does not say it.
type Line = (Text, char, Option<Text>);

const BUSY: Line = (WORKING_WORD, icon::LOADER, Some(BUSY_ONES));
const WORKING: Line = (GROUP_WORKING, icon::LOADER, None);
const ASLEEP: Line = (Text("Hidden until later", "Masqués jusqu'à plus tard"), icon::ALARM, None);
const ARCHIVED: Line = (ARCHIVED_ONES, icon::ARCHIVE, None);
const IDLE: Line = (Text("Inactive", "Inactifs"), icon::PAUSE, Some(IDLE_ONES));
const BARE: Line = (Text("No conversations", "Aucune conversation"), icon::MESSAGE_DASHED, Some(BARE_ONES));
const SHELF: Line = (Text("Archived projects", "Projets archivés"), icon::FOLDER_ARCHIVE, None);
const BUSY_ONES: Text = Text(
    "Every conversation in these projects is at work. A project moves down once one needs you.",
    "Toutes les conversations de ces projets sont au travail. Un projet redescend dès que l'une d'elles a besoin de vous.",
);
const IDLE_ONES: Text = Text(
    "Nothing runs in these projects and nothing waits on you. A project moves up once a conversation starts or needs you.",
    "Rien ne tourne dans ces projets et rien ne vous attend. Un projet remonte dès qu'une conversation démarre ou a besoin de vous.",
);
const BARE_ONES: Text = Text(
    "No conversation in these projects, running or stopped. Choose one to start a conversation.",
    "Aucune conversation dans ces projets, ni active ni arrêtée. Choisissez-en un pour lancer une conversation.",
);

/// Where the rows begin another day. Those with a pin come first, and have none; so do those that were put away. Those
/// of one day alone have none either: each says its own time.
pub(super) fn days(card: &mut Card, view: &View) {
    let (mut days, mut last) = (Vec::new(), None);
    for (place, row) in card.rows.iter().enumerate() {
        let thread = view.machines.store(row.seat).and_then(|store| store.thread(row.thread));
        let Some(thread) = thread.filter(|thread| !thread.pinned && !thread.archived) else {
            continue;
        };
        let at = crate::order::spoken(thread);
        let day = local(at).date_naive();
        if last.replace(day) != Some(day) {
            days.push((place, at));
        }
    }
    card.days = if days.len() > 1 { days } else { Vec::new() };
}

impl Sidebar {
    /// How many conversations of any project were archived, as the projects say it before any of them is known.
    fn archived(&self, view: &View) -> usize {
        let shown = self.machines(view).into_iter().flat_map(|(_, store)| {
            let only = self.display().only(store);
            store.projects.iter().filter(move |project| only.is_none_or(|only| only == project.id))
        });
        let count = |project: &Project| {
            project.archived_threads.unwrap_or_default().saturating_sub(project.done_threads.unwrap_or_default())
        };
        shown.map(|project| count(project) as usize).sum()
    }

    /// Whether the archived conversations of every project are shown, which the core has to say.
    pub fn shows_archived(&self) -> bool {
        self.display().recent && self.open.contains(&Part::Archived)
    }

    /// Draws them, each under its line once there is something in it.
    pub(super) fn parts(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (idle, parts): (&[Card], &[Card]),
        orders: &mut Vec<Order>,
    ) {
        for card in parts {
            let (part, count, line) = match card.part {
                Some(Part::Working) => (Part::Working, card.rows.len(), WORKING),
                Some(Part::Asleep) => (Part::Asleep, card.rows.len(), ASLEEP),
                Some(Part::Archived) => (Part::Archived, self.archived(view).max(card.rows.len()), ARCHIVED),
                Some(Part::Busy | Part::Idle | Part::Bare | Part::Shelf) | None => continue,
            };
            if count > 0 && self.part(ui, view, part, (line, count)) {
                if part == Part::Archived && card.rows.is_empty() {
                    ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover());
                } else {
                    self.card(ui, view, card, orders);
                }
            }
        }
        if self.shows_archived() && !self.asked {
            orders.extend(self.machines(view).into_iter().map(|(seat, _)| Order::PutAway(None).on(seat)));
        }
        self.asked = self.shows_archived();
        let (mut bare, rest): (Vec<_>, Vec<_>) = idle.iter().partition(|card| card.part == Some(Part::Bare));
        bare.sort_by_cached_key(|card| card.project.map(|project| shelf::by_name(view, (card.seat, project))));
        for (part, line, cards) in [(Part::Idle, IDLE, rest), (Part::Bare, BARE, bare)] {
            if !cards.is_empty() && self.part(ui, view, part, (line, cards.len())) {
                cards.into_iter().for_each(|card| self.card(ui, view, card, orders));
            }
        }
        let shelf = std::mem::take(&mut self.listing.shelf);
        if !shelf.is_empty() && self.part(ui, view, Part::Shelf, (SHELF, shelf.len())) {
            let mut shown = shelf.clone();
            shown.sort_by_cached_key(|one| shelf::by_name(view, *one));
            for one in shown {
                self.anchor.around(ui, ("shelved", one), |ui| shelf::archived(ui, view, one, orders));
            }
        }
        self.listing.shelf = shelf;
    }

    /// The cards over them: the projects where all is at work, then the others.
    pub(super) fn cards(&mut self, ui: &mut Ui, view: &View, (cards, more): (&[Card], bool), orders: &mut Vec<Order>) {
        let busy = cards.iter().take_while(|card| self.is_busy(card)).count();
        let (busy, open) = cards.split_at(busy);
        if !busy.is_empty() {
            if self.part(ui, view, Part::Busy, (BUSY, busy.len())) {
                busy.iter().for_each(|card| self.card(ui, view, card, orders));
            }
            let edge = ui.allocate_response(vec2(ui.available_width(), 11.0), Sense::hover()).rect;
            ui.painter().hline(edge.x_range(), edge.top() + 0.5, Theme::hairline(view.set.theme.border));
        }
        open.iter().for_each(|card| self.card(ui, view, card, orders));
        if cards.is_empty() && more {
            let place = ui.allocate_response(vec2(ui.available_width(), SMALL), Sense::hover()).rect;
            nothing(ui, view.set, place, view.set.words.say(NO_ACTIVE));
        }
    }

    /// The line of one of them. Says whether it is open.
    fn part(&mut self, ui: &mut Ui, view: &View, part: Part, ((name, sign, tip), count): (Line, usize)) -> bool {
        let (set, name) = (view.set, view.set.words.say(name));
        let place = ui.allocate_response(vec2(ui.available_width(), LINE + 1.0), Sense::hover()).rect;
        self.anchor.meets(&Spot::line(id(part), place.y_range()));
        if part != Part::Busy {
            ui.painter().hline(place.x_range(), place.top() + 0.5, Theme::hairline(set.theme.border));
        }
        let said = format!("{name} · {count}");
        let ink = if part == Part::Working { set.theme.accent } else { set.theme.muted };
        let fold = Fold { id: id(part), name, said: &said, sign: Some((sign, ink)), count, tip };
        if fold.show(ui, set, (place.with_min_y(place.top() + 1.0), 0.0), self.open.contains(&part)).clicked() {
            toggle(&mut self.open, part);
        }
        let open = self.open.contains(&part);
        ui.add_space(if open { 2.0 } else { 0.0 });
        open
    }
}

/// What has the keyboard when it is on the line of a part.
pub(super) fn id(part: Part) -> Id {
    Id::unique(("part", part))
}
