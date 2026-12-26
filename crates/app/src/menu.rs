//! The lines of a menu, and the menu of a conversation, the same in the list and in the title bar.

mod away;
mod conversation;
mod goes;
mod moves;

pub use away::{Later, SHOW_NOW, SNOOZE, days, put_off_under};
pub use conversation::{COPY_LINK, conversation, courses, link};
pub use goes::{going, moves_at_all};
pub use moves::{Leaving, To};

use crate::{
    app::Order,
    sheet::{COPIED, IS_COPIED, Look, Setter, press},
    texts::Text,
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Color32, Id, Key, Modifiers, Popup, Rect, Response, Sense, SetOpenCommand, Ui, pos2, vec2};
use std::hash::Hash;

pub const PIN: Text = Text("Pin", "Épingler");
pub const UNPIN: Text = Text("Unpin", "Désépingler");
const LINE: f32 = 34.0;

/// Opens under what was pressed.
pub fn under(pressed: &Response, inside: impl FnOnce(&mut Ui)) {
    Popup::menu(pressed).gap(6.0).show(inside);
}

/// Opens where the second button was pressed, or from the keyboard as the menus of a system do.
pub fn beside(ui: &Ui, row: &Response, inside: impl FnOnce(&mut Ui)) {
    let asked = row.has_focus() && ui.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::F10));
    let menu = Popup::context_menu(row);
    let menu = if asked { menu.open_memory(SetOpenCommand::Bool(true)) } else { menu };
    // Opened by the keyboard it has no place of its own. It stays where it opened: the list goes on moving under it,
    // and a line that leaves the pointer as it is pressed closes the menu.
    let id = Popup::default_response_id(row);
    let placeless = Popup::is_id_open(ui.ctx(), id) && Popup::position_of_id(ui.ctx(), id).is_none();
    let menu = if asked || placeless {
        let (key, here) = (id.with("place"), row.rect.left_bottom());
        let place = ui.data_mut(|data| {
            if asked {
                data.insert_temp(key, here);
            }
            data.get_temp(key).unwrap_or(here)
        });
        menu.at_position(place)
    } else {
        menu
    };
    menu.show(inside);
}

/// Whether what a menu opens on is drawn for the first time since it was closed: it is asked for then.
pub fn opens(ui: &Ui, what: impl Hash + std::fmt::Debug) -> bool {
    let (id, now) = (Id::unique(("opens", what)), ui.ctx().cumulative_frame_nr());
    let last = ui.data_mut(|data| std::mem::replace(data.get_temp_mut_or(id, 0), now));
    last + 1 < now
}

fn line(ui: &mut Ui, set: &Setter, mark: Option<char>, name: &str, end: Option<char>) -> Response {
    lines(ui, set, (mark, end, set.theme.foreground), name, None)
}

/// A line, with what comes of it under its name.
fn lines(
    ui: &mut Ui,
    set: &Setter,
    (mark, end, ink): (Option<char>, Option<char>, Color32),
    name: &str,
    about: Option<&str>,
) -> Response {
    let theme = set.theme;
    let text = set.line(name, Theme::text(Face::Text, TEXT_BODY, ink), 320.0);
    let about = about.map(|about| set.line(about, Theme::text(Face::Text, TEXT_META, theme.subtle), 320.0));
    let under = about.as_ref().map_or(0.0, |about| about.size().y);
    let wide = text.size().x.max(about.as_ref().map_or(0.0, |about| about.size().x));
    let width = 54.0 + wide + if end.is_some() { 26.0 } else { 0.0 };
    let place = ui.allocate_response(vec2(width.max(212.0), LINE + under), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    let middle = place.top() + LINE / 2.0;
    let quiet = if ink == theme.foreground { theme.muted } else { ink };
    for (mark, x) in [(mark, place.left() + 18.0), (end, place.right() - 17.0)] {
        if let Some(mark) = mark {
            let mark = set.icon(mark, 16.0, quiet);
            ui.painter().galley(pos2(x, middle) - mark.size() / 2.0, mark, quiet);
        }
    }
    ui.painter().galley(pos2(place.left() + 37.0, middle - text.size().y / 2.0), text, ink);
    if let Some(about) = about {
        ui.painter().galley(pos2(place.left() + 37.0, place.bottom() - 7.0 - under), about, theme.subtle);
    }
    pressed
}

/// The name of the lines that follow.
pub fn head(ui: &mut Ui, set: &Setter, name: &str) {
    let name = set.line(name, Theme::text(Face::Title, TEXT_META, set.theme.foreground), f32::INFINITY);
    let place = ui.allocate_response(vec2(name.size().x + 24.0, 30.0), Sense::hover()).rect;
    ui.painter().galley(place.left_center() + vec2(12.0, -name.size().y / 2.0), name, set.theme.foreground);
}

/// One line. Says whether it was chosen, which closes the menu.
pub fn item(ui: &mut Ui, set: &Setter, mark: char, name: &str) -> bool {
    let chosen = line(ui, set, Some(mark), name, None).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// One line that copies a text. It says so for a moment, and the menu closes after that.
pub fn copies(ui: &mut Ui, set: &Setter, (mark, name): (char, &str), text: &str, orders: &mut Vec<Order>) {
    let (id, now) = (Id::unique(("copies", name, text)), ui.input(|input| input.time));
    let frame = ui.ctx().cumulative_frame_nr();
    // What was copied before the menu was closed says nothing of this one.
    let since = ui.data_mut(|data| {
        let (since, last) = data.remove_temp::<(f64, u64)>(id).filter(|(_, last)| last + 1 >= frame)?;
        data.insert_temp(id, (since, last.max(frame)));
        Some(now - since)
    });
    if since.is_some_and(|since| since < COPIED) {
        lines(ui, set, (Some(icon::CHECK), None, set.theme.foreground), set.words.say(IS_COPIED), None);
    } else if line(ui, set, Some(mark), name, None).clicked() {
        orders.push(Order::Copy(text.into()));
        ui.data_mut(|data| data.insert_temp(id, (now, frame)));
        ui.ctx().request_repaint_after_secs(COPIED as f32);
    } else if since.is_some() {
        ui.data_mut(|data| data.remove::<(f64, u64)>(id));
        ui.close();
    }
}

/// The same, with what there is to know under its name.
pub fn told(ui: &mut Ui, set: &Setter, mark: char, name: &str, about: &str) -> bool {
    let chosen = lines(ui, set, (Some(mark), None, set.theme.foreground), name, Some(about)).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// One word to put in the place of another.
pub fn word(ui: &mut Ui, set: &Setter, name: &str) -> bool {
    let chosen = line(ui, set, None, name, None).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// One line that opens others beside it.
pub fn more(ui: &mut Ui, set: &Setter, mark: char, name: &str) -> Response {
    line(ui, set, Some(mark), name, Some(icon::CHEVRON_RIGHT))
}

/// One line that takes something away, and opens the one that does it.
pub fn grave(ui: &mut Ui, set: &Setter, name: &str, about: Option<&str>) -> Response {
    lines(ui, set, (Some(icon::TRASH), Some(icon::CHEVRON_RIGHT), set.theme.danger), name, about)
}

/// One line, with the key that does the same.
pub fn keyed(ui: &mut Ui, set: &Setter, mark: char, name: &str, key: &str) -> bool {
    let line = line(ui, set, Some(mark), name, None);
    let key = set.line(key, Theme::text(Face::Mono, TEXT_META, set.theme.subtle), f32::INFINITY);
    ui.painter().galley(line.rect.right_center() - vec2(16.0, 0.0) - key.size() / 2.0, key, set.theme.subtle);
    if line.clicked() {
        ui.close();
    }
    line.clicked()
}

/// One line of a list that is counted.
pub fn numbered(ui: &mut Ui, set: &Setter, number: usize, name: &str) -> bool {
    let line = line(ui, set, None, name, None);
    let number = crate::sheet::meta(set, number.to_string(), set.theme.subtle);
    ui.painter().galley(line.rect.left_center() + vec2(18.0, 0.0) - number.size() / 2.0, number, set.theme.subtle);
    if line.clicked() {
        ui.close();
    }
    line.clicked()
}

/// A line that is on or off, with what it does under its name.
pub fn choice(ui: &mut Ui, set: &Setter, on: bool, name: &str, about: Option<&str>) -> bool {
    let line = lines(ui, set, (on.then_some(icon::CHECK), None, set.theme.foreground), name, about);
    line.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    line.clicked()
}

pub fn rule(ui: &mut Ui, set: &Setter) {
    let place = ui.allocate_response(vec2(20.0, 11.0), Sense::hover()).rect;
    ui.painter().hline(place.shrink2(vec2(9.0, 0.0)).x_range(), place.center().y, Theme::hairline(set.theme.border));
}

/// The place of a small button that opens a menu, or does something, at the end of a line.
pub fn small(ui: &Ui, set: &Setter, id: Id, center: egui::Pos2, mark: char, name: &str) -> Response {
    let place = Rect::from_center_size(center, vec2(30.0, 30.0));
    let pressed = press(ui, id, place, name, Look::Bare, set.theme).on_hover_text(name);
    let ink = if pressed.hovered() { set.theme.foreground } else { set.theme.suggestion };
    let mark = set.icon(mark, 15.0, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    pressed
}
