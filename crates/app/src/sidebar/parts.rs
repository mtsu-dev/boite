//! What the list folds under one line each, at its end: the conversations that were put off, the projects where nothing
//! goes on, those that were archived. Without its projects, the conversations at work and the archived ones too.

use super::{
    HEAD, LINE, Sidebar,
    pieces::{GROUP_WORKING, fold},
    toggle,
};
use crate::{
    app::{Order, View},
    card::tile,
    cut, menu,
    order::{Card, Part},
    sheet::{Look, press},
    store::Store,
    texts::{ARCHIVED_ONES, COPY_PATH, REMOVE_IT, RESTORE, Text},
    theme::{FRAME_GAP, Face, RADIUS_LG, TEXT_BODY, Theme, icon},
    times::local,
};
use api::{
    ProjectId,
    projects::{Archive, ArchiveParams, Project, ProjectParams, Remove},
};
use egui::{Id, Rect, Sense, Ui, containers::menu::SubMenu, pos2, vec2};

const ASLEEP: Text = Text("Hidden until later", "Masqués jusqu'à plus tard");
const SHELF: Text = Text("Archived projects", "Projets archivés");
const RESTORE_IT: Text = Text("Restore {}", "Restaurer {}");

/// Where the rows begin another day. Those with a pin come first, and have none; so do those that were put away.
pub(super) fn days(card: &mut Card, store: &Store) {
    let (mut days, mut last) = (Vec::new(), None);
    for (place, row) in card.rows.iter().enumerate() {
        let Some(thread) = store.thread(row.thread).filter(|thread| !thread.pinned && !thread.archived) else {
            continue;
        };
        let at = crate::order::spoken(thread);
        let day = local(at).date_naive();
        if last.replace(day) != Some(day) {
            days.push((place, at));
        }
    }
    card.days = days;
}

impl Sidebar {
    /// How many conversations of any project were archived, as the projects say it before any of them is known.
    fn archived(&self, store: &Store) -> usize {
        let only = self.display().only(store);
        let shown = store.projects.iter().filter(|project| only.is_none_or(|only| only == project.id));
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
        let words = view.set.words;
        for card in parts {
            let (part, count, name) = match card.part {
                Some(Part::Working) => (Part::Working, card.rows.len(), GROUP_WORKING),
                Some(Part::Asleep) => (Part::Asleep, card.rows.len(), ASLEEP),
                Some(Part::Archived) => (Part::Archived, self.archived(view.store).max(card.rows.len()), ARCHIVED_ONES),
                Some(Part::Idle | Part::Shelf) | None => continue,
            };
            let name = format!("{} · {count}", words.say(name));
            if count > 0 && self.part(ui, view, part, &name) {
                if part == Part::Archived && card.rows.is_empty() {
                    ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover());
                } else {
                    self.card(ui, view, card, orders);
                }
            }
        }
        if self.shows_archived() && !self.asked {
            orders.push(Order::PutAway(None));
        }
        self.asked = self.shows_archived();
        if !idle.is_empty() && self.part(ui, view, Part::Idle, &words.idle(idle.len())) {
            idle.iter().for_each(|card| self.card(ui, view, card, orders));
        }
        let shelf = std::mem::take(&mut self.listing.shelf);
        if !shelf.is_empty() && self.part(ui, view, Part::Shelf, &format!("{} · {}", words.say(SHELF), shelf.len())) {
            shelve(ui, view, &shelf, orders);
        }
        self.listing.shelf = shelf;
    }

    /// The line of one of them. Says whether it is open.
    fn part(&mut self, ui: &mut Ui, view: &View, part: Part, name: &str) -> bool {
        let place = ui.allocate_response(vec2(ui.available_width(), HEAD + FRAME_GAP), Sense::hover()).rect;
        let place = place.with_max_y(place.top() + HEAD);
        ui.painter().rect_filled(place, RADIUS_LG, view.set.theme.card);
        let open = self.open.contains(&part);
        if fold(ui, view.set, id(part), place.shrink2(vec2(4.0, 0.0)), open, name) {
            toggle(&mut self.open, part);
        }
        self.open.contains(&part)
    }
}

/// What has the keyboard when it is on the line of a part.
pub(super) fn id(part: Part) -> Id {
    Id::unique(("part", part))
}

/// The projects that were archived, each with the way to have it back.
fn shelve(ui: &mut Ui, view: &View, shelf: &[ProjectId], orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let tall = LINE * shelf.len() as f32 + 8.0;
    let card = ui.allocate_response(vec2(ui.available_width(), tall + FRAME_GAP), Sense::hover()).rect;
    ui.painter().rect_filled(card.with_max_y(card.top() + tall), RADIUS_LG, theme.card);
    for (nth, project) in shelf.iter().enumerate() {
        let place = pos2(card.left() + 4.0, card.top() + 4.0 + LINE * nth as f32);
        let place = Rect::from_min_size(place, vec2(card.width() - 8.0, LINE));
        let Some(project) = view.store.project(*project).filter(|_| ui.is_rect_visible(place)) else {
            continue;
        };
        let id = Id::unique(("shelf", project.id));
        let row = press(ui, id, place, &project.name, Look::Bare, theme).on_hover_text(&project.path);
        menu::beside(ui, &row, |ui| choices(ui, view, project, orders));
        menu::under(&row, |ui| choices(ui, view, project, orders));
        tile(ui, set, project, pos2(place.left() + 14.0, place.center().y));
        let name = set.line(&project.name, Theme::text(Face::Text, TEXT_BODY, theme.muted), f32::INFINITY);
        let line = Rect::from_min_max(pos2(place.left() + 31.0, place.top()), place.max - vec2(40.0, 0.0));
        cut::line(ui, name, line, theme.card);
        let back = pos2(place.right() - 18.0, place.center().y);
        let said = words.fill(RESTORE_IT, &project.name);
        if menu::small(ui, set, id.with("back"), back, icon::AGAIN, &said).clicked() {
            orders.push(restored(project.id));
        }
    }
}

fn restored(project_id: ProjectId) -> Order {
    Order::tell::<Archive>(ArchiveParams { project_id, archived: Some(false) })
}

fn choices(ui: &mut Ui, view: &View, project: &Project, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    if menu::item(ui, set, icon::AGAIN, words.say(RESTORE)) {
        orders.push(restored(project.id));
    }
    menu::copies(ui, set, (icon::COPY, words.say(COPY_PATH)), &project.path, orders);
    let remove = menu::grave(ui, set, words.say(crate::card::REMOVE), Some(words.say(crate::card::REMOVED)));
    SubMenu::new().show(ui, &remove, |ui| {
        if menu::item(ui, set, icon::TRASH, &words.fill(REMOVE_IT, &project.name)) {
            orders.push(Order::tell::<Remove>(ProjectParams { project_id: project.id }));
        }
    });
}
