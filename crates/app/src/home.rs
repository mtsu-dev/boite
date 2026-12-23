//! The page before a conversation: the sentence that says where it will begin, and the box under it.

use crate::{
    app::{Order, View},
    card::tile,
    composer::Composer,
    cut,
    search::Sought,
    sheet::{Look, press},
    texts::Text,
    theme::{COLUMN, Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use api::projects::Project;
use egui::{Color32, Id, Pos2, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, text::LayoutJob, vec2};

const START_IN: Text = Text("Start a conversation in", "Lancer une conversation dans");
const ON_MACHINE: Text = Text("on", "sur");
const IN_FOLDER: Text = Text("in", "dans");
const A_FOLDER: Text = Text("a folder to choose", "un dossier à choisir");
const PROJECT: Text = Text("Project", "Projet");
const CHANGE_PROJECT: Text = Text("Change project", "Changer de projet");
const TITLE: f32 = 24.0;
/// The project in the sentence: how tall it is, where its name begins, and what comes after it.
const TALL: f32 = 54.0;
const NAME: f32 = 41.0;
const END: f32 = 35.0;
const GAP: f32 = 8.0;
const IN_WORKTREE: Text = Text("in a worktree", "dans un worktree");

pub fn show(ui: &mut Ui, view: &View, page: Rect, composer: &mut Composer, orders: &mut Vec<Order>) {
    let center = pos2(page.center().x, page.top() + page.height() * 0.354);
    let project = view.project().and_then(|id| view.store.project(id));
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
    let width = room.min(COLUMN);
    let area = Rect::from_min_size(pos2(center.x - width / 2.0, center.y + 79.0), vec2(width, 0.0));
    composer.show(ui, view, area, orders);
}

/// In a narrow page the machine is not said, then the name of the project is cut.
fn sentence(ui: &Ui, view: &View, project: Option<&Project>, (center, room): (Pos2, f32), orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let said = |text: &str| set.line(text, Theme::text(Face::Title, TITLE, theme.foreground), f32::INFINITY);
    let before = said(words.say(START_IN));
    let name = said(project.map_or(words.say(A_FOLDER), |project| &project.name));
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
    let of = project.map_or(words.say(A_FOLDER), |project| &project.name);
    let pressed = press(ui, Id::unique("project"), place, &format!("{}: {of}", words.say(PROJECT)), Look::Drawn, theme);
    let fill = if pressed.hovered() { theme.card.blend(theme.hover) } else { theme.card };
    ui.painter().rect(place, RADIUS_MD, fill, Theme::hairline(theme.border), StrokeKind::Inside);
    let sign = pos2(place.left() + 23.0, center.y);
    if let Some(project) = project {
        tile(ui, set, project, sign);
    } else {
        let mark = set.icon(icon::FOLDER_PLUS, 18.0, theme.muted);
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
        orders.push(if project.is_some() { Order::Seek(Sought::Project) } else { Order::Browse(None) });
    }
}
