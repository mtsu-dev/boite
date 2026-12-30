//! What stands before the name of a project, and the counts that have a line of their own under it.

use super::{Open, head::Room};
use super::{id, ring, tile};
use crate::{
    app::{Order, Reached, View},
    naming::{Named, Naming},
    pages::roster,
    phrases::Counted,
    sheet::{Look, Setter, press},
    texts::{ARCHIVED_ONES, Text, WORKING_WORD},
    theme::{Face, RADIUS_SM, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::projects::Project;
use egui::{FontId, Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

const FOLDER_GONE: Text = Text("Folder not found", "Dossier introuvable");

/// What stands before the name: the grip of one that a person can move, its tile, and its machine once several are
/// listed. Says where the name begins.
pub fn signs(ui: &Ui, view: &View, (project, open, room): (&Project, Open, Room), at: Pos2) -> f32 {
    let (set, theme, tells) = (view.set, view.set.theme, view.machines.is_several());
    let step = if !room.has_archived() || (open.moves && tells) { 4.0 } else { 8.0 };
    let mut left = at.x;
    if open.moves {
        let grip = set.icon(icon::GRIP, 16.0, theme.muted);
        ui.painter().galley(pos2(left, at.y - grip.size().y / 2.0), grip, theme.muted);
        left += 16.0 + step;
    }
    tile(ui, set, project, pos2(left + 9.0, at.y));
    left += 18.0 + step;
    if tells {
        let reached = view.machines.reached(view.seat);
        let ink = if reached == Reached::Ready { theme.muted } else { theme.danger };
        let sign = set.icon(roster::sign_of(view.machines, view.seat), 14.0, ink);
        ui.painter().galley(pos2(left, at.y - sign.size().y / 2.0), sign, ink);
        let said = format!("{} · {}", view.machines.name(view.seat), set.words.say(reached.word()));
        let place = Rect::from_min_size(pos2(left, at.y - 9.0), vec2(14.0, 18.0));
        label(ui, id(project.id).with("machine"), place, &said);
        left += 14.0 + step;
    }
    left
}

/// Says something of a sign to who points at it, and to who cannot see it.
pub fn label(ui: &Ui, id: Id, place: Rect, said: &str) {
    let heard = ui.interact(place, id, Sense::hover());
    heard.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    heard.on_hover_text(said);
}

/// Whether a person gives this project another name.
pub fn is_renamed(project: &Project, naming: &Option<Naming>) -> bool {
    naming.as_ref().is_some_and(|name| name.what == Named::Project(project.id))
}

/// The field for it, in the place of the name.
pub fn rename(ui: &mut Ui, set: &Setter, place: Rect, naming: &mut Option<Naming>, orders: &mut Vec<Order>) {
    let Some(name) = naming else { return };
    let middle = place.center().y;
    let place = Rect::from_min_max(pos2(place.left(), middle - 12.0), pos2(place.right() - 14.0, middle + 12.0));
    if name.field(ui, set, place, FontId::new(TEXT_TITLE, Face::Title.into()), orders) {
        *naming = None;
    }
}

/// The sign of a project whose folder is gone, from `left`.
pub fn gone(ui: &Ui, set: &Setter, id: Id, left: Pos2) {
    let sign = set.icon(icon::FOLDER_X, 13.0, set.theme.danger);
    ui.painter().galley(left - vec2(0.0, sign.size().y / 2.0), sign, set.theme.danger);
    let place = Rect::from_min_size(left - vec2(0.0, 9.0), vec2(13.0, 18.0));
    label(ui, id.with("gone"), place, set.words.say(FOLDER_GONE));
}

/// The ring of work. What a machine that is away was at stands still, without its colour.
pub fn work(ui: &Ui, theme: &Theme, center: Pos2, away: bool) {
    if away {
        ui.painter().circle_stroke(center, 4.25, egui::Stroke::new(1.5, theme.muted));
    } else {
        ring(ui, theme, center);
    }
}

/// A count on a line of its own in the card, over the part it opens: the head of a narrow list has no room for it.
pub fn under(ui: &Ui, view: &View, project: &Project, place: Rect, (what, count, on): (Counted, usize, bool)) -> bool {
    let (set, theme, middle) = (view.set, view.set.theme, place.center().y);
    let said = set.words.counted(&project.name, count, what);
    if on {
        ui.painter().rect_filled(place, RADIUS_SM, theme.active);
    }
    let pressed = press(ui, Id::unique((what as u8, project.id)), place, &said, Look::Bare, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(on));
    let ink = if on { theme.foreground } else { crate::sheet::ink(ui, &pressed, theme) };
    let left = place.left() + 10.0;
    let name = if what == Counted::Working {
        // The last one can end while the pointer is over the list, which keeps the line.
        if count > 0 {
            work(ui, theme, pos2(left + 5.0, middle), view.machines.reached(view.seat) != Reached::Ready);
        }
        (WORKING_WORD, 16.0)
    } else {
        let mark = set.icon(icon::ARCHIVE, 12.0, ink);
        ui.painter().galley(pos2(left, middle - mark.size().y / 2.0), mark, ink);
        (ARCHIVED_ONES, 18.0)
    };
    let text = |text: String| set.line(text, Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY);
    let (name, step) = (text(set.words.say(name.0).into()), name.1);
    ui.painter().galley(pos2(left + step, middle - name.size().y / 2.0), name, ink);
    let number = text(count.to_string());
    ui.painter().galley(pos2(place.right() - 10.0 - number.size().x, middle - number.size().y / 2.0), number, ink);
    pressed.on_hover_text(said).clicked()
}
