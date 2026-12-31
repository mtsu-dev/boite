//! Choosing the folder of a new project among those of a machine.

use crate::{
    app::{Order, Reached, View},
    cut, menu,
    sheet::{Look, Setter, press},
    store::News,
    texts::{CANCEL, MACHINE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::projects::{Add, AddParams, Browsed};
use egui::{
    Align2, Color32, Context, FontId, Frame, Galley, Id, Key, Margin, Modal, Pos2, Rect, ScrollArea, Sense, StrokeKind,
    TextEdit, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

const CHOOSE_FOLDER: Text = Text("Choose this folder", "Choisir ce dossier");
const FOLDER_PATH: Text = Text("Path of a folder", "Chemin d'un dossier");
const FOLDER_ABOVE: Text = Text("Folder above", "Dossier parent");
const SIZE: Vec2 = vec2(520.0, 440.0);
const LINE: f32 = 36.0;
const FIELD: f32 = 38.0;
/// How tall a button is at the end of a dialog, and what is between two.
pub const HIGH: f32 = 34.0;
const GAP: f32 = 8.0;

/// The browser while it is open.
#[derive(Default)]
pub struct Folders {
    at: Option<Browsed>,
    /// What is written: a path to go to, or the beginning of a name in the folder.
    written: String,
}

impl Folders {
    pub fn found(&mut self, folder: Browsed) {
        self.written.clone_from(&folder.path);
        self.at = Some(folder);
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let (set, theme) = (view.set, view.set.theme);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(16)).fill(theme.overlay());
        let mut chosen = false;
        let shown = Modal::new(Id::unique("folders")).frame(frame).show(ui.ctx(), |ui| {
            let size = SIZE.min(room(ui.ctx()));
            let area = ui.allocate_response(size, Sense::hover()).rect;
            // The machine has a line of its own where one has no room for all.
            let above = if view.machines.is_several() && size.x < SIZE.x { HIGH + GAP } else { 0.0 };
            self.field(ui, set, area.with_max_y(area.top() + FIELD), orders);
            let list = Rect::from_min_max(
                pos2(area.left(), area.top() + FIELD + 8.0),
                pos2(area.right(), area.bottom() - 44.0 - above),
            );
            self.list(ui, set, list, orders);
            machine(ui, view, area.left_bottom() - vec2(0.0, above), orders);
            let path = self.at.as_ref().map(|at| at.path.clone());
            let choose = end(ui, set, area.right_bottom(), set.words.say(CHOOSE_FOLDER), Look::Primary);
            if let Some(path) = path.filter(|_| choose.1) {
                orders.push(Order::ask::<Add>(AddParams { path, name: None }, News::Begun));
                chosen = true;
            }
            end(ui, set, choose.0 - vec2(GAP, 0.0), set.words.say(CANCEL), Look::Bare).1
        });
        !(chosen || shown.inner || shown.should_close())
    }

    fn field(&mut self, ui: &mut Ui, set: &Setter, place: Rect, orders: &mut Vec<Order>) {
        let theme = set.theme;
        ui.painter().rect(place, 10, theme.background, Theme::hairline(theme.edge), StrokeKind::Inside);
        let id = Id::unique("folder path");
        let mark = set.icon(icon::FOLDER, 16.0, theme.muted);
        ui.painter().galley(pos2(place.left() + 12.0, place.center().y - 8.0), mark, theme.muted);
        let edit = TextEdit::singleline(&mut self.written)
            .id(id)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(FontId::new(TEXT_META, Face::Mono.into()))
            .text_color(theme.foreground);
        let inside = Rect::from_min_max(pos2(place.left() + 38.0, place.top() + 10.0), place.max - vec2(12.0, 8.0));
        let field = ui.place(inside, edit.desired_width(inside.width()));
        field.widget_info(|| egui::WidgetInfo::text_edit(true, "", &self.written, set.words.say(FOLDER_PATH)));
        if field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            orders.push(Order::Browse(Some(self.written.clone())));
        }
        if ui.memory(|memory| memory.focused().is_none()) {
            field.request_focus();
        }
    }

    fn list(&self, ui: &mut Ui, set: &Setter, area: Rect, orders: &mut Vec<Order>) {
        let Some(at) = &self.at else { return };
        // What is written after the folder names those to show.
        let begun =
            self.written.strip_prefix(&*at.path).unwrap_or_default().trim_start_matches(['/', '\\']).to_lowercase();
        let up = at.parent.iter().map(|path| (icon::ARROW_UP, set.words.say(FOLDER_ABOVE), path));
        let inside = at.directories.iter().filter(|folder| folder.name.to_lowercase().starts_with(&begun));
        let lines: Vec<_> = up.chain(inside.map(|folder| (icon::FOLDER, &*folder.name, &folder.path))).collect();
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).id_salt(&at.path), |ui| {
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, LINE, lines.len(), |ui, seen| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (mark, name, path) in &lines[seen] {
                    let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
                    let pressed = press(ui, Id::unique(("folder", path)), place, name, Look::Bare, set.theme);
                    let mark = set.icon(*mark, 16.0, set.theme.muted);
                    ui.painter().galley(pos2(place.left() + 12.0, place.center().y - 8.0), mark, set.theme.muted);
                    let text = set.line(*name, Theme::text(Face::Text, TEXT_BODY, set.theme.foreground), f32::INFINITY);
                    let line = Rect::from_min_max(pos2(place.left() + 38.0, place.top()), place.max - vec2(12.0, 0.0));
                    cut::line(ui, text, line);
                    if pressed.clicked() {
                        orders.push(Order::Browse(Some((*path).clone())));
                    }
                }
            });
        });
    }
}

/// Whose folders these are, and those of which other machine a person can have instead.
fn machine(ui: &Ui, view: &View, at: Pos2, orders: &mut Vec<Order>) {
    let (set, machines) = (view.set, view.machines);
    if !machines.is_several() {
        return;
    }
    let ink = set.theme.foreground;
    let name = machines.name(view.seat);
    let text = set.line(name, Theme::text(Face::Text, TEXT_META, ink), 180.0);
    let place = Align2::LEFT_BOTTOM.anchor_size(at, vec2(text.size().x + 66.0, HIGH));
    let said = format!("{}: {name}", set.words.say(MACHINE));
    let pressed = press(ui, end_id("machine"), place, &said, Look::Outline, set.theme);
    for (mark, left) in [(icon::MONITOR, place.left() + 12.0), (icon::CHEVRON_DOWN, place.right() - 24.0)] {
        let mark = set.icon(mark, 14.0, set.theme.muted);
        ui.painter().galley(pos2(left, place.center().y - 7.0), mark, set.theme.muted);
    }
    ui.painter().galley(pos2(place.left() + 34.0, place.center().y - text.size().y / 2.0), text, ink);
    menu::under(&pressed, |ui| {
        for (seat, _) in machines.all() {
            if (seat == view.seat || machines.reached(seat) == Reached::Ready)
                && menu::choice(ui, set, seat == view.seat, machines.name(seat), None)
            {
                orders.push(Order::Browse(None).on(seat));
                ui.close();
            }
        }
    });
}

/// How large what is in a dialog can be. Something of the window shows on each side of it.
pub fn room(ctx: &Context) -> Vec2 {
    ctx.content_rect().size() - vec2(72.0, 72.0)
}

/// Where the lower right corners of these buttons are from that of their dialog, in lines that are no wider than this, and
/// how tall the lines are. The first is the one in the corner.
pub fn ends(set: &Setter, names: &[&str], width: f32) -> (Vec<Vec2>, f32) {
    let (mut at, mut all) = (Vec2::ZERO, Vec::new());
    for name in names {
        let wide = own(set, name, set.theme.foreground).1.x;
        if at.x < 0.0 && wide - at.x > width {
            at = vec2(0.0, at.y - HIGH - GAP);
        }
        all.push(at);
        at.x -= wide + GAP;
    }
    (all, HIGH - at.y)
}

/// The name on a button, and how large the button is.
fn own(set: &Setter, name: &str, ink: Color32) -> (Arc<Galley>, Vec2) {
    let text = set.line(name, Theme::text(Face::Title, TEXT_BODY, ink), f32::INFINITY);
    let size = vec2(text.size().x + 32.0, HIGH);
    (text, size)
}

/// What the keyboard knows the button of this name by.
pub fn end_id(name: &str) -> Id {
    Id::unique(("folders", name))
}

/// A button whose lower right corner is `at`: its lower left one, and whether it was pressed.
pub fn end(ui: &Ui, set: &Setter, at: Pos2, name: &str, look: Look) -> (Pos2, bool) {
    let ink = if look == Look::Primary { set.theme.accent_ink } else { set.theme.foreground };
    let (text, size) = own(set, name, ink);
    let place = Align2::RIGHT_BOTTOM.anchor_size(at, size);
    let pressed = press(ui, end_id(name), place, name, look, set.theme).clicked();
    ui.painter().galley(place.center() - text.size() / 2.0, text, ink);
    (place.left_bottom(), pressed)
}
