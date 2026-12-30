//! The page before a conversation: the sentence that says where it will begin, and the box under it.

mod phone;
mod sentence;

use crate::{
    app::{Order, View},
    backdrop::Backdrop,
    composer::Composer,
    drafts::Wish,
    palette::Line,
    sheet::{Look, meta, press},
    texts::Text,
    theme::{Ground, RADIUS_MD, Theme, icon},
    welcome::first,
    words::Words,
};
use api::projects::{Project, ProjectKind};
use egui::{Color32, Id, Pos2, Rect, Role, Sense, Shape, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use sentence::Sentence;
use std::iter;

const DRAFTS: Text = Text("Drafts", "Brouillons");
const DRAFTS_ABOUT: Text = Text(
    "A folder of its own for each conversation, in Documents/Boite",
    "Un dossier par conversation, dans Documents/Boite",
);
const OWN_FOLDER: Text = Text("Work in a folder of mine", "Travailler dans un de mes dossiers");
const INCOGNITO: Text = Text("Incognito", "Incognito");
const GO_INCOGNITO: Text = Text(
    "Start this conversation incognito: nothing of it is kept once you leave it",
    "Démarrer cette conversation en incognito : rien n'en reste une fois que vous la quittez",
);
const GO_ORDINARY: Text = Text("Start an ordinary conversation instead", "Démarrer plutôt une conversation normale");
const IS_INCOGNITO: Text = Text(
    "Incognito: this conversation and its folder are erased when you leave it",
    "Incognito : cette conversation et son dossier sont effacés quand vous la quittez",
);
/// Around the sentence and the box, over the sentence and between the two.
const SIDE: f32 = 20.0;
const OVER: f32 = 24.0;
const APART: f32 = 20.0;
/// How much of the room that is left goes over them: they ride a little above the middle.
const HIGH: f32 = 3.0 / 7.0;
/// How tall the box is before anything is written in it.
const BOX: f32 = 137.8;

pub fn show(
    ui: &mut Ui,
    view: &View,
    page: Rect,
    (composer, backdrop): (&mut Composer, &mut Backdrop),
    orders: &mut Vec<Order>,
) {
    if first::is_due(view) {
        return first::show(ui, view, page, orders);
    }
    let project = view.project().and_then(|id| view.store.project(id)).filter(|project| project.kind.is_none());
    if crate::phone::is_on(ui.ctx()) {
        return phone::show(ui, view, (page, project), (composer, backdrop), orders);
    }
    let isolated = composer.drafts.get(view.shown).is_some_and(|written| written.worktree == Some(true));
    let width = (page.width() - 2.0 * SIDE).min(Theme::column(ui.ctx()));
    let under = ui.painter().add(Shape::Noop);
    let sentence = Sentence::new(view, (project, isolated), width);
    let spare = page.height() - OVER - sentence.size.y - APART - composer.height.max(BOX);
    let top = page.top() + spare.max(0.0) * HIGH + OVER;
    let words = sentence.show(ui, view, pos2(page.center().x, top), orders);
    let area = Rect::from_min_size(pos2(page.center().x - width / 2.0, words.bottom() + APART), vec2(width, 0.0));
    composer.show(ui, view, area, orders);
    backdrop.show(ui, page, [words, area.with_max_y(area.top() + composer.height)], under);
    if view.is_apart() {
        apart(ui, view, pos2(area.center().x, area.top() + composer.height + 24.0), orders);
    }
}

/// Under the box of a conversation of no project: what incognito means, or the way to a folder of the person.
fn apart(ui: &Ui, view: &View, center: Pos2, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let (mark, text) = if view.is_private() { (icon::MASK, IS_INCOGNITO) } else { (icon::FOLDER_OPEN, OWN_FOLDER) };
    let said = set.words.say(text);
    let galley = meta(set, said, theme.muted);
    let place = Rect::from_center_size(center, galley.size() + vec2(44.0, 14.0));
    if view.is_private() {
        let told = ui.interact(place, Id::unique("incognito about"), Sense::hover());
        told.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    } else if press(ui, Id::unique("own folder"), place, said, Look::Bare, theme).clicked() {
        orders.push(Order::Browse(None));
    }
    let mark = set.icon(mark, 14.0, theme.muted);
    ui.painter().galley(place.left_center() + vec2(18.0, 0.0) - mark.size() / 2.0, mark, theme.muted);
    ui.painter().galley(place.min + vec2(32.0, 7.0), galley, theme.muted);
}

/// The switch at the end of the title bar, for a conversation of no project that is not sent yet.
pub fn incognito(ui: &Ui, view: &View, right: Pos2, orders: &mut Vec<Order>) {
    if !view.is_apart() {
        return;
    }
    let (set, theme, on) = (view.set, view.set.theme, view.is_private());
    let name = set.words.say(INCOGNITO);
    let ink = if on { theme.accent_text } else { theme.muted };
    let said = meta(set, name, ink);
    let size = vec2(said.size().x + 38.0, 30.0);
    let place = Rect::from_min_size(right - vec2(size.x, 15.0), size);
    let pressed = press(ui, Id::unique("incognito"), place, name, Look::Drawn, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_toggled(on.into()));
    // A material shows through the frame, and no patch of a plain colour is laid on it.
    let ground = if theme.glass { Color32::TRANSPARENT } else { theme.seen(ui.ctx(), Ground::Frame, place.center()) };
    let ground = if on || pressed.hovered() { ground.blend(theme.active) } else { ground };
    ui.painter().rect_filled(place, RADIUS_MD, ground);
    let mark = set.icon(icon::MASK, 16.0, ink);
    ui.painter().galley(place.left_center() + vec2(16.0, 0.0) - mark.size() / 2.0, mark, ink);
    ui.painter().galley(pos2(place.left() + 28.0, place.center().y - said.size().y / 2.0), said, ink);
    if pressed.on_hover_text(set.words.say(if on { GO_ORDINARY } else { GO_INCOGNITO })).clicked() {
        orders.push(Order::Draft(Wish::Incognito));
    }
}

/// The sign of an incognito conversation, in the title bar. Says where the room before it ends.
pub fn private(ui: &Ui, view: &View, right: Pos2) -> f32 {
    if !view.is_private() {
        return right.x;
    }
    let (set, theme) = (view.set, view.set.theme);
    let said = meta(set, set.words.say(INCOGNITO), theme.muted);
    let size = vec2(said.size().x + 32.0, 24.0);
    let place = Rect::from_min_size(right - vec2(size.x, 12.0), size);
    ui.painter().rect(
        place,
        RADIUS_MD,
        theme.card,
        Theme::hairline(theme.card.blend(theme.border)),
        StrokeKind::Inside,
    );
    let mark = set.icon(icon::MASK, 13.0, theme.muted);
    ui.painter().galley(place.left_center() + vec2(14.0, 0.0) - mark.size() / 2.0, mark, theme.muted);
    ui.painter().galley(pos2(place.left() + 24.0, place.center().y - said.size().y / 2.0), said, theme.muted);
    let about = set.words.say(IS_INCOGNITO);
    let told = ui.interact(place, Id::unique("incognito"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, about));
    told.on_hover_text(about);
    place.left() - 8.0
}

/// Where a new conversation can begin on a machine, for the search: the drafts first, then the projects. What is written
/// goes along.
pub fn places<'a>(view: &View<'a>, projects: Vec<Line<'a>>) -> Vec<Line<'a>> {
    let words = view.set.words;
    let settles = |project| {
        let wish = if view.is_front() { Wish::Settle(project) } else { Wish::Hand(view.seat, project) };
        Order::Draft(wish)
    };
    let drafts = Line {
        mark: icon::FOLDER_OPEN,
        title: words.say(DRAFTS),
        beside: words.say(DRAFTS_ABOUT),
        on: view.is_apart(),
        order: settles(view.store.apart()),
        ..Line::default()
    };
    let own = projects.into_iter().filter(|line| line.project.is_none_or(|project| project.kind.is_none()));
    let now = view.project().filter(|_| view.is_front());
    let own = own.map(|line| {
        let project = line.project.map(|project| project.id);
        Line { on: project == now, order: settles(project), ..line }
    });
    iter::once(drafts).chain(own).collect()
}

/// The core has one name for the drafts, and a person reads it in their language wherever a project is said.
pub fn name(projects: &mut [Project], words: &Words) {
    for project in projects.iter_mut().filter(|project| project.kind == Some(ProjectKind::Drafts)) {
        if project.name != words.say(DRAFTS) {
            project.name = words.say(DRAFTS).into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drafts_are_named_in_the_language_of_the_person() {
        let project = |name: &str, kind: serde_json::Value| -> Project {
            let id = api::ProjectId::new();
            let project = serde_json::json!({ "id": id, "name": name, "path": "", "createdAt": 0, "kind": kind });
            serde_json::from_value(project).unwrap()
        };
        let mut projects = [project("Drafts", "drafts".into()), project("Drafts", serde_json::Value::Null)];
        name(&mut projects, Words::of("fr"));
        assert_eq!(projects.each_ref().map(|project| &*project.name), ["Brouillons", "Drafts"]);
        name(&mut projects, Words::of("en"));
        assert_eq!(projects[0].name, "Drafts");
    }
}
