//! The page before a conversation: the sentence that says where it will begin, and the box under it.

use crate::{
    app::{Order, Shown, View},
    card::tile,
    composer::Composer,
    cut,
    drafts::Wish,
    palette::Line,
    search::Sought,
    sheet::{Look, meta, press},
    spelling::answers,
    texts::{PROJECT, Text},
    theme::{Face, RADIUS_MD, TEXT_META, TITLEBAR, Theme, icon},
    welcome::first,
    words::Words,
};
use api::projects::{Project, ProjectKind};
use egui::{Color32, Id, Pos2, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, text::LayoutJob, vec2};

const START_IN: Text = Text("Start a conversation in", "Lancer une conversation dans");
const ON_MACHINE: Text = Text("on", "sur");
const IN_FOLDER: Text = Text("in", "dans");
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
const CHANGE_PROJECT: Text = Text("Change project", "Changer de projet");
const TITLE: f32 = 24.0;
/// The project in the sentence: how tall it is, where its name begins, and what comes after it.
const TALL: f32 = 54.0;
const NAME: f32 = 41.0;
const END: f32 = 35.0;
const GAP: f32 = 8.0;
const IN_WORKTREE: Text = Text("in a worktree", "dans un worktree");

pub fn show(ui: &mut Ui, view: &View, page: Rect, composer: &mut Composer, orders: &mut Vec<Order>) {
    if first::is_due(view) {
        return first::show(ui, view, page, orders);
    }
    let center = pos2(page.center().x, page.top() + page.height() * 0.354);
    let project = view.project().and_then(|id| view.store.project(id)).filter(|project| project.kind.is_none());
    let room = page.width() - 40.0;
    sentence(ui, view, project, (center, room), orders);
    if let Some(project) = project {
        let mut place = LayoutJob::default();
        place.append(view.set.words.say(IN_FOLDER), 0.0, Theme::text(Face::Text, TEXT_META, view.set.theme.subtle));
        place.append(&project.path, 4.0, Theme::text(Face::Mono, TEXT_META, view.set.theme.muted));
        if composer.drafts.get(view.shown).is_some_and(|written| written.worktree == Some(true)) {
            let isolated = view.set.words.say(IN_WORKTREE);
            place.append(isolated, 8.0, Theme::text(Face::Text, TEXT_META, view.set.theme.accent_text));
        }
        (place.wrap.max_width, place.wrap.max_rows) = (room, 1);
        let place = view.set.job(place);
        ui.painter().galley(center + vec2(0.0, 48.5) - place.size() / 2.0, place, Color32::PLACEHOLDER);
    }
    let width = room.min(Theme::column(ui.ctx()));
    let area = Rect::from_min_size(pos2(center.x - width / 2.0, center.y + 79.0), vec2(width, 0.0));
    composer.show(ui, view, area, orders);
    if view.is_apart() {
        apart(ui, view, pos2(center.x, area.top() + composer.height + 26.0), orders);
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
pub fn incognito(ui: &Ui, view: &View, right: f32, orders: &mut Vec<Order>) {
    if !view.is_apart() {
        return;
    }
    let (set, theme, on) = (view.set, view.set.theme, view.is_private());
    let name = set.words.say(INCOGNITO);
    let ink = if on { theme.accent_text } else { theme.muted };
    let said = meta(set, name, ink);
    let size = vec2(said.size().x + 38.0, 30.0);
    let place = Rect::from_min_size(pos2(right - size.x, TITLEBAR / 2.0 - 15.0), size);
    let pressed = press(ui, Id::unique("incognito"), place, name, Look::Drawn, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_toggled(on.into()));
    let ground = if on || pressed.hovered() { theme.frame.blend(theme.active) } else { theme.frame };
    ui.painter().rect_filled(place, RADIUS_MD, ground);
    let mark = set.icon(icon::MASK, 16.0, ink);
    ui.painter().galley(place.left_center() + vec2(16.0, 0.0) - mark.size() / 2.0, mark, ink);
    ui.painter().galley(pos2(place.left() + 28.0, place.center().y - said.size().y / 2.0), said, ink);
    if pressed.on_hover_text(set.words.say(if on { GO_ORDINARY } else { GO_INCOGNITO })).clicked() {
        orders.push(Order::Draft(Wish::Incognito));
    }
}

/// The sign of an incognito conversation, in the title bar. Says where the room before it ends.
pub fn private(ui: &Ui, view: &View, right: f32) -> f32 {
    if !view.is_private() {
        return right;
    }
    let (set, theme) = (view.set, view.set.theme);
    let said = meta(set, set.words.say(INCOGNITO), theme.muted);
    let size = vec2(said.size().x + 32.0, 24.0);
    let place = Rect::from_min_size(pos2(right - size.x, TITLEBAR / 2.0 - 12.0), size);
    ui.painter().rect(place, RADIUS_MD, theme.card, Theme::hairline(theme.border), StrokeKind::Inside);
    let mark = set.icon(icon::MASK, 13.0, theme.muted);
    ui.painter().galley(place.left_center() + vec2(14.0, 0.0) - mark.size() / 2.0, mark, theme.muted);
    ui.painter().galley(pos2(place.left() + 24.0, place.center().y - said.size().y / 2.0), said, theme.muted);
    let about = set.words.say(IS_INCOGNITO);
    let told = ui.interact(place, Id::unique("incognito"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, about));
    told.on_hover_text(about);
    place.left() - 8.0
}

/// Where a new conversation can begin, for the search: the drafts first, then the projects. What is written goes along.
pub fn places<'a>(view: &View<'a>, projects: Vec<Line<'a>>, written: &str) -> Vec<Line<'a>> {
    let words = view.set.words;
    let settles = |line: Line<'a>| match line.order {
        Order::Show(Shown::Draft(project)) => Line { order: Order::Draft(Wish::Settle(Some(project))), ..line },
        _ => line,
    };
    let drafts = Line {
        mark: icon::FOLDER_OPEN,
        title: words.say(DRAFTS),
        beside: words.say(DRAFTS_ABOUT),
        on: view.is_apart(),
        order: Order::Draft(Wish::Settle(view.store.apart())),
        ..Line::default()
    };
    let own = projects.into_iter().filter(|line| line.project.is_none_or(|project| project.kind.is_none()));
    let drafts = Some(drafts).filter(|line| answers(line.title, written));
    drafts.into_iter().chain(own.map(settles)).collect()
}

/// The core has one name for the drafts, and a person reads it in their language wherever a project is said.
pub fn name(projects: &mut [Project], words: &Words) {
    for project in projects.iter_mut().filter(|project| project.kind == Some(ProjectKind::Drafts)) {
        if project.name != words.say(DRAFTS) {
            project.name = words.say(DRAFTS).into();
        }
    }
}

/// In a narrow page the machine is not said, then the name of the project is cut.
fn sentence(ui: &Ui, view: &View, project: Option<&Project>, (center, room): (Pos2, f32), orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let said = |text: &str| set.line(text, Theme::text(Face::Title, TITLE, theme.foreground), f32::INFINITY);
    let before = said(words.say(START_IN));
    let name = said(project.map_or(words.say(DRAFTS), |project| &project.name));
    let machine = said(&format!("{} {}", words.say(ON_MACHINE), view.store.machine));
    let button = |name: f32| NAME + name + END;
    let least = before.size().x + GAP;
    let whole = least + button(name.size().x) + GAP + machine.size().x;
    let after = whole <= room && !view.store.machine.is_empty();
    let wide = if after { name.size().x } else { name.size().x.min(room - least - button(0.0)).max(20.0) };
    let width = if after { whole } else { least + button(wide) };

    let left = center.x - width / 2.0;
    let place = Rect::from_center_size(center, vec2(width, TALL));
    let read = ui.interact(place, Id::unique("sentence"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words.say(START_IN)));
    let line = |x: f32, tall: f32| pos2(x, center.y - tall / 2.0);
    ui.painter().galley(line(left, before.size().y), before, theme.foreground);
    let place = Rect::from_min_size(line(left + least, TALL), vec2(button(wide), TALL));
    let of = project.map_or(words.say(DRAFTS), |project| &project.name);
    let pressed = press(ui, Id::unique("project"), place, &format!("{}: {of}", words.say(PROJECT)), Look::Drawn, theme);
    let fill = if pressed.hovered() { theme.card.blend(theme.hover) } else { theme.card };
    ui.painter().rect(place, RADIUS_MD, fill, Theme::hairline(theme.border), StrokeKind::Inside);
    let sign = pos2(place.left() + 23.0, center.y);
    if let Some(project) = project {
        tile(ui, set, project, sign);
    } else {
        let mark = set.icon(icon::FOLDER_OPEN, 18.0, theme.muted);
        ui.painter().galley(sign - mark.size() / 2.0, mark, theme.muted);
    }
    let text = Rect::from_min_size(line(place.left() + NAME, name.size().y), vec2(wide, name.size().y));
    cut::line(ui, name, text, fill);
    let chevron = set.icon(icon::CHEVRON_DOWN, 14.0, theme.muted);
    ui.painter().galley(pos2(text.right() + 15.0, center.y) - chevron.size() / 2.0, chevron, theme.muted);
    if after {
        ui.painter().galley(line(place.right() + GAP, machine.size().y), machine, theme.foreground);
    }
    if pressed.on_hover_text(words.say(CHANGE_PROJECT)).clicked() {
        orders.push(Order::Seek(Sought::Project));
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
