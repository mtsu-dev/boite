//! The lines of a menu, and the menu of a conversation, the same in the list and in the title bar.

mod away;
mod conversation;
mod fixed;
mod goes;
mod moves;
mod walk;

pub use away::{Later, SHOW_NOW, SNOOZE, days, kept, put_off_under};
pub use conversation::{COPY_LINK, conversation, courses, link};
pub use fixed::fixed;
pub use goes::{can_go, going, moves_at_all, targets};
pub use moves::{Leaving, To};
pub use walk::walk;

use crate::{
    app::{Order, View},
    form,
    habits::Control,
    pages::Page,
    sheet::{Look, Setter, press},
    texts::{CUSTOMIZE, HIDE_BUTTON, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon, raised},
};
use egui::{Color32, Id, Key, Modifiers, Popup, Rect, Response, ScrollArea, Sense, SetOpenCommand, Ui, pos2, vec2};
use std::hash::Hash;

pub const PIN: Text = Text("Pin", "Épingler");
pub const UNPIN: Text = Text("Unpin", "Désépingler");
const LINE: f32 = 33.0;
/// A menu under the pointer is no wider than this for a word at the end of a line.
const WIDEST: f32 = 308.0;
const LEAST: f32 = 188.0;
/// A line that says more under its name.
const TWICE: f32 = 48.0;
/// Where its name begins, and what is free at its end.
const INSET: f32 = 39.0;
const END: f32 = 13.0;
const SWITCH: egui::Vec2 = vec2(28.0, 16.0);

/// The lines of a menu that are too many for it, which shows this height of them. By itself it would shrink to the room
/// that is left under what was pressed, where the menu can open above.
pub fn tall(ui: &Ui, most: f32) -> ScrollArea {
    let most = most.min(ui.ctx().content_rect().height() - 24.0);
    ScrollArea::vertical().max_height(most).min_scrolled_height(most)
}

/// Opens under what was pressed.
pub fn under(pressed: &Response, inside: impl FnOnce(&mut Ui)) {
    let style = pressed.ctx.style_of(pressed.ctx.theme());
    fixed(Popup::menu(pressed), pressed).gap(6.0).frame(raised(&style)).show(inside);
}

/// Opens where the second button was pressed, or from the keyboard as the menus of a system do.
pub fn beside(ui: &Ui, row: &Response, inside: impl FnOnce(&mut Ui)) {
    let asked = row.has_focus() && ui.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::F10));
    // Apart from the card the same button may open.
    let id = Popup::default_response_id(row).with("beside");
    let menu = Popup::context_menu(row).id(id);
    let menu = if asked { menu.open_memory(SetOpenCommand::Bool(true)) } else { menu };
    // Opened by the keyboard it has no place of its own. It stays where it opened: the list goes on moving under it,
    // and a line that leaves the pointer as it is pressed closes the menu.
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
    menu.frame(raised(ui.style())).show(inside);
}

/// Whether that menu is open: what it is about stays lit under it.
pub fn is_beside(ui: &Ui, id: Id) -> bool {
    Popup::is_id_open(ui.ctx(), id.with("popup").with("beside"))
}

/// What the second button opens on a button that can be put away.
pub fn put_away(ui: &Ui, view: &View, button: &Response, control: Control, orders: &mut Vec<Order>) {
    let set = view.set;
    beside(ui, button, |ui| {
        if item(ui, set, icon::EYE_OFF, set.words.say(HIDE_BUTTON)) {
            orders.push(view.store.hidden.turned(control));
        }
        if item(ui, set, icon::SLIDERS, set.words.say(CUSTOMIZE)) {
            orders.push(Order::Setting(Page::Appearance, Some("window.habits.hidden")));
        }
    });
}

/// Whether what a menu opens on is drawn for the first time since it was closed: it is asked for then.
pub fn opens(ui: &Ui, what: impl Hash + std::fmt::Debug) -> bool {
    let (id, now) = (Id::unique(("opens", what)), ui.ctx().cumulative_frame_nr());
    let last = ui.data_mut(|data| std::mem::replace(data.get_temp_mut_or(id, 0), now));
    last + 1 < now
}

fn line(ui: &mut Ui, set: &Setter, mark: Option<char>, name: &str, end: Option<char>) -> Response {
    lines(ui, set, (mark, end, set.theme.foreground), name, None, 0.0)
}

/// A line, with what comes of it under its name, and room for what is `beside` it.
fn lines(
    ui: &mut Ui,
    set: &Setter,
    look: (Option<char>, Option<char>, Color32),
    name: &str,
    about: Option<&str>,
    beside: f32,
) -> Response {
    laid(ui, set, look, name, (about, false), beside)
}

/// The same, with what comes of it at the right: after the name as long as there is room, else under it.
fn laid(
    ui: &mut Ui,
    set: &Setter,
    (mark, end, ink): (Option<char>, Option<char>, Color32),
    name: &str,
    (about, right): (Option<&str>, bool),
    beside: f32,
) -> Response {
    let theme = set.theme;
    let text = set.line(name, Theme::text(Face::Text, TEXT_BODY, ink), 320.0);
    let most = if right { WIDEST - 2.0 * END } else { 320.0 };
    let about = about.map(|about| set.line(about, Theme::text(Face::Text, TEXT_META, theme.subtle), most));
    let size = about.as_ref().map_or(egui::Vec2::ZERO, |about| about.size());
    let aside = if beside > 0.0 { beside + 8.0 } else { 0.0 };
    let closes = if end.is_some() { 24.0 } else { 0.0 };
    let after = right && INSET + text.size().x + 8.0 + size.x + END + closes <= WIDEST;
    let is_under = about.is_some() && !after;
    let from = if right && !after { END } else { INSET };
    let wide = if after { INSET + text.size().x + 8.0 + size.x } else { (INSET + text.size().x).max(from + size.x) };
    let tall = if is_under { TWICE } else { LINE };
    let place = ui.allocate_response(vec2((wide + END + closes + aside).max(LEAST), tall), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    walk(ui, &pressed);
    let middle = place.top() + if is_under { 14.5 } else { LINE / 2.0 };
    let quiet = if ink == theme.foreground { theme.muted } else { ink };
    for (mark, x) in [(mark, place.left() + 20.0), (end, place.right() - 20.0)] {
        if let Some(mark) = mark {
            let mark = set.icon(mark, 16.0, quiet);
            ui.painter().galley(pos2(x, middle) - mark.size() / 2.0, mark, quiet);
        }
    }
    ui.painter().galley(pos2(place.left() + INSET, middle - text.size().y / 2.0), text, ink);
    if let Some(about) = about {
        let left =
            if right { place.right() - END - if after { closes } else { 0.0 } - size.x } else { place.left() + INSET };
        let line = if after { middle } else { middle + 20.0 };
        ui.painter().galley(pos2(left, line - size.y / 2.0), about, theme.subtle);
    }
    pressed
}

/// The name of the lines that follow.
pub fn head(ui: &mut Ui, set: &Setter, name: &str) {
    let name = set.line(name, Theme::text(Face::Title, TEXT_META, set.theme.foreground), f32::INFINITY);
    let place = ui.allocate_response(vec2(name.size().x + 24.0, 30.0), Sense::hover()).rect;
    ui.painter().galley(place.left_center() + vec2(END, -name.size().y / 2.0), name, set.theme.foreground);
}

/// One line. Says whether it was chosen, which closes the menu.
pub fn item(ui: &mut Ui, set: &Setter, mark: char, name: &str) -> bool {
    let chosen = line(ui, set, Some(mark), name, None).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// The same in red, for what takes something out of the list. It stands last.
pub fn last(ui: &mut Ui, set: &Setter, mark: char, name: &str) -> bool {
    let chosen = lines(ui, set, (Some(mark), None, set.theme.danger), name, None, 0.0).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// One line that copies a text.
pub fn copies(ui: &mut Ui, set: &Setter, (mark, name): (char, &str), text: &str, orders: &mut Vec<Order>) {
    if item(ui, set, mark, name) {
        orders.push(Order::Copy(text.into()));
    }
}

/// The same, with what there is to know under its name.
pub fn told(ui: &mut Ui, set: &Setter, mark: char, name: &str, about: &str) -> bool {
    let chosen = lines(ui, set, (Some(mark), None, set.theme.foreground), name, Some(about), 0.0).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// The same, with it at the right in the menu of a row.
pub fn aside(ui: &mut Ui, set: &Setter, mark: char, name: &str, (about, right): (&str, bool)) -> bool {
    let look = (Some(mark), None, set.theme.foreground);
    let chosen = laid(ui, set, look, name, (Some(about), right), 0.0).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// One word to put in the place of another.
pub fn word(ui: &mut Ui, set: &Setter, name: &str) -> bool {
    let chosen = wider(ui, set, name);
    if chosen {
        ui.close();
    }
    chosen
}

/// One word that shows more of what it is in, which stays open.
pub fn wider(ui: &mut Ui, set: &Setter, name: &str) -> bool {
    line(ui, set, None, name, None).clicked()
}

/// One line that opens others beside it.
pub fn more(ui: &mut Ui, set: &Setter, mark: char, name: &str) -> Response {
    line(ui, set, Some(mark), name, Some(icon::CHEVRON_RIGHT))
}

/// One line that takes something away, and opens the one that does it.
pub fn grave(ui: &mut Ui, set: &Setter, name: &str, about: (Option<&str>, bool)) -> Response {
    laid(ui, set, (Some(icon::TRASH), Some(icon::CHEVRON_RIGHT), set.theme.danger), name, about, 0.0)
}

/// One line, with the key that does the same.
pub fn keyed(ui: &mut Ui, set: &Setter, mark: char, name: &str, key: &str) -> bool {
    let key = set.line(key, Theme::text(Face::Mono, TEXT_META, set.theme.subtle), f32::INFINITY);
    let line = lines(ui, set, (Some(mark), None, set.theme.foreground), name, None, key.size().x);
    ui.painter().galley(line.rect.right_center() - vec2(END + key.size().x, key.size().y / 2.0), key, set.theme.subtle);
    if line.clicked() {
        ui.close();
    }
    line.clicked()
}

/// One line of a list that is counted.
pub fn numbered(ui: &mut Ui, set: &Setter, number: usize, name: &str) -> bool {
    let line = line(ui, set, None, name, None);
    let number = crate::sheet::meta(set, number.to_string(), set.theme.subtle);
    ui.painter().galley(line.rect.left_center() + vec2(20.0, 0.0) - number.size() / 2.0, number, set.theme.subtle);
    if line.clicked() {
        ui.close();
    }
    line.clicked()
}

/// A line that is on or off, with what it does under its name.
pub fn choice(ui: &mut Ui, set: &Setter, on: bool, name: &str, about: Option<&str>) -> bool {
    let line = lines(ui, set, (on.then_some(icon::CHECK), None, set.theme.foreground), name, about, 0.0);
    line.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    line.clicked()
}

/// A line with its sign and a switch at its end. What it does is under the pointer.
pub fn turned(ui: &mut Ui, set: &Setter, on: bool, (mark, name): (char, &str), about: &str) -> bool {
    let line = lines(ui, set, (Some(mark), None, set.theme.foreground), name, None, SWITCH.x);
    line.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    let place = Rect::from_center_size(line.rect.right_center() - vec2(END + SWITCH.x / 2.0, 0.0), SWITCH);
    let way = ui.ctx().animate_bool_with_time(line.id, on, 0.15);
    form::track(ui.painter(), set.theme, place, way);
    line.on_hover_text(about).clicked()
}

pub fn rule(ui: &mut Ui, set: &Setter) {
    let place = ui.allocate_response(vec2(20.0, 10.0), Sense::hover()).rect;
    ui.painter().hline(place.shrink2(vec2(END, 0.0)).x_range(), place.center().y, Theme::hairline(set.theme.border));
}

/// The place of a small button that opens a menu, or does something, at the end of a line.
pub fn small(ui: &Ui, set: &Setter, id: Id, center: egui::Pos2, mark: char, name: &str) -> Response {
    bare(ui, set, id, center, mark, name).on_hover_text(name)
}

/// The same for one that says more than its name under the pointer.
pub fn bare(ui: &Ui, set: &Setter, id: Id, center: egui::Pos2, mark: char, name: &str) -> Response {
    let place = Rect::from_center_size(center, vec2(30.0, 30.0));
    let pressed = press(ui, id, place, name, Look::Bare, set.theme);
    let ink = if pressed.hovered() { set.theme.foreground } else { set.theme.muted };
    let mark = set.icon(mark, 16.0, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    pressed
}

/// One at the end of a line of the list, whose sign is as small as its text.
pub fn slight(ui: &Ui, set: &Setter, id: Id, center: egui::Pos2, mark: (char, f32), name: &str) -> Response {
    faint(ui, set, id, center, mark, name).on_hover_text(name)
}

/// The same for one that says more than its name under the pointer.
pub fn faint(ui: &Ui, set: &Setter, id: Id, center: egui::Pos2, (mark, size): (char, f32), name: &str) -> Response {
    let pressed = press(ui, id, Rect::from_center_size(center, vec2(30.0, 30.0)), name, Look::Bare, set.theme);
    let ink = if pressed.hovered() { set.theme.foreground } else { set.theme.muted };
    let mark = set.icon(mark, size, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    pressed
}
