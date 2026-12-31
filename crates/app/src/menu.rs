//! The lines of a menu, and the menu of a conversation, the same in the list and in the title bar.

mod away;
mod conversation;
mod docked;
mod fixed;
mod further;
mod goes;
mod moves;
mod walk;

pub use away::{Later, SHOW_NOW, SNOOZE, days, kept, put_off_under};
pub use conversation::{COPY_LINK, conversation, courses, link};
pub use docked::{shows, wide, within};
pub use fixed::fixed;
pub use further::{further, presses};
pub use goes::{can_go, going, moves_at_all, targets};
pub use moves::{Leaving, To};
pub use walk::walk;

use crate::{
    app::{Order, View},
    form,
    habits::Control,
    over,
    pages::Page,
    phone,
    sheet::{Look, Setter, ink, press},
    texts::{BACK, CUSTOMIZE, HIDE_BUTTON, Text},
    theme::{Face, TEXT_META, Theme, icon, raised},
};
use egui::{
    Color32, Id, Key, Modifiers, Popup, Rect, Response, Role, ScrollArea, Sense, SetOpenCommand, Ui, WidgetInfo, pos2,
    vec2,
};
use std::hash::Hash;

pub const PIN: Text = Text("Pin", "Épingler");
pub const UNPIN: Text = Text("Unpin", "Désépingler");
const LINE: f32 = 33.0;
/// A menu under the pointer is no wider than this for a word at the end of a line.
const WIDEST: f32 = 308.0;
const LEAST: f32 = 188.0;
/// How much taller a line is for a finger.
const FINGER: f32 = 15.0;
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
    lists(fixed(Popup::menu(pressed), pressed).gap(6.0).frame(raised(&style)), pressed, inside);
}

/// The same for a button that says no more than that it opens them: they are about this.
pub fn about(pressed: &Response, name: &str, inside: impl FnOnce(&mut Ui)) {
    if pressed.clicked() {
        presses(&pressed.ctx, pressed.id, name);
    }
    under(pressed, inside);
}

/// Shows lines that lead to others from a menu that has its place and its frame.
pub fn staged(menu: Popup<'_>, inside: impl FnOnce(&mut Ui)) {
    let (ctx, id) = (menu.ctx().clone(), menu.get_id());
    if !shows(menu, |ui| if phone::is_on(ui.ctx()) { further::stages(ui, id, |_| {}, inside) } else { inside(ui) }) {
        further::leaves(&ctx, id);
    }
}

/// Shows its lines, and on a phone over them what they are for: what was pressed says it.
fn lists(menu: Popup<'_>, pressed: &Response, inside: impl FnOnce(&mut Ui)) {
    let (ctx, id) = (pressed.ctx.clone(), menu.get_id());
    if !phone::is_on(&ctx) {
        shows(menu, inside);
        return;
    }
    let key = id.with("title");
    if let Some((_, name)) = further::pressed(&ctx).filter(|(what, _)| *what == pressed.id) {
        ctx.data_mut(|data| data.insert_temp(key, name));
    }
    let title = |ui: &mut Ui| {
        let name = ui.data(|data| data.get_temp::<String>(key)).unwrap_or_default();
        if !name.is_empty() {
            named(ui, &name, Theme::of(ui.ctx()).muted);
        }
    };
    let is_open = shows(menu, |ui| further::stages(ui, id, title, inside));
    if !is_open {
        further::leaves(&ctx, id);
    }
}

/// What a sheet is for, over its lines.
pub fn named(ui: &mut Ui, name: &str, ink: Color32) {
    let (said, format) = (name, Theme::text(Face::Title, TEXT_META, ink));
    let mut job = egui::text::LayoutJob::single_section(name.into(), format);
    job.wrap.max_width = ui.available_width() - 2.0 * END;
    job.halign = egui::Align::Center;
    let name = ui.painter().layout_job(job);
    let place = ui.allocate_response(vec2(ui.available_width(), name.size().y + 12.0), Sense::hover());
    says(&place, said);
    ui.painter().galley(place.rect.center_top(), name, ink);
}

/// Has what is painted here be one that a reader of the screen finds on a phone.
pub fn says(place: &Response, said: &str) {
    if phone::is_on(&place.ctx) {
        place.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    }
}

/// Opens where the second button was pressed, or from the keyboard as the menus of a system do.
pub fn beside(ui: &Ui, row: &Response, inside: impl FnOnce(&mut Ui)) {
    let asked = row.has_focus() && ui.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::F10));
    // Apart from the card the same button may open.
    let id = Popup::default_response_id(row).with("beside");
    if row.long_touched() {
        over::taps();
    }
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
    lists(menu.frame(raised(ui.style())), row, inside);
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
    // A sheet has the width for it nowhere but under the name.
    let right = right && !phone::is_on(ui.ctx());
    let (is_phone, (_, letters)) = (phone::is_on(ui.ctx()), phone::grown(ui.ctx()));
    // On a phone each line goes from edge to edge, as tall as a finger.
    let (least, widest, more) =
        if is_phone { (ui.min_size().x.max(LEAST), ui.available_width(), FINGER) } else { (LEAST, WIDEST, 0.0) };
    let aside = if beside > 0.0 { beside + 8.0 } else { 0.0 };
    let closes = if end.is_some() { 24.0 } else { 0.0 };
    // There it ends with the screen, which may be narrower than a menu.
    let room = if is_phone { (widest - INSET - END - closes - aside).max(0.0) } else { 320.0 };
    let text = set.line(name, Theme::text(Face::Text, letters, ink), room);
    let most = if right { widest - 2.0 * END } else { room };
    let said = about;
    let about = about.map(|about| set.line(about, Theme::text(Face::Text, TEXT_META, theme.subtle), most));
    let size = about.as_ref().map_or(egui::Vec2::ZERO, |about| about.size());
    let after = right && INSET + text.size().x + 8.0 + size.x + END + closes <= widest;
    let is_under = about.is_some() && !after;
    let from = if right && !after { END } else { INSET };
    let wide = if after { INSET + text.size().x + 8.0 + size.x } else { (INSET + text.size().x).max(from + size.x) };
    let tall = if is_under { TWICE } else { LINE } + more;
    let place = ui.allocate_response(vec2((wide + END + closes + aside).max(least), tall), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    if let Some(said) = said {
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(said));
    }
    walk(ui, &pressed);
    let middle = place.top() + if is_under { 14.5 } else { LINE / 2.0 } + more / 2.0;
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
    let said = name;
    let name = set.line(name, Theme::text(Face::Title, TEXT_META, set.theme.foreground), f32::INFINITY);
    let place = ui.allocate_response(vec2(name.size().x + 24.0, 30.0), Sense::hover());
    says(&place, said);
    ui.painter().galley(place.rect.left_center() + vec2(END, -name.size().y / 2.0), name, set.theme.foreground);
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

/// The line that leads back from the lines that another one opened, which it is called after.
fn back(ui: &mut Ui, set: &Setter, name: &str) -> Response {
    let back = line(ui, set, Some(icon::CHEVRON_LEFT), "", None);
    back.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}, {name}", set.words.say(BACK))));
    let format = Theme::text(Face::Title, phone::grown(ui.ctx()).1, set.theme.foreground);
    let name = set.line(name, format, back.rect.width() - INSET - END);
    let left = back.rect.left_center() + vec2(INSET, -name.size().y / 2.0);
    ui.painter().galley(left, name, set.theme.foreground);
    back
}

/// One line that takes something away, and opens the one that does it.
pub fn grave(ui: &mut Ui, set: &Setter, name: &str, about: (Option<&str>, bool)) -> Response {
    laid(ui, set, (Some(icon::TRASH), Some(icon::CHEVRON_RIGHT), set.theme.danger), name, about, 0.0)
}

/// One line, with the key that does the same. A phone has none to press.
pub fn keyed(ui: &mut Ui, set: &Setter, mark: char, name: &str, key: &str) -> bool {
    if phone::is_on(ui.ctx()) {
        return item(ui, set, mark, name);
    }
    let key = set.line(key, Theme::text(Face::Mono, TEXT_META, set.theme.subtle), f32::INFINITY);
    let line = lines(ui, set, (Some(mark), None, set.theme.foreground), name, None, key.size().x);
    ui.painter().galley(line.rect.right_center() - vec2(END + key.size().x, key.size().y / 2.0), key, set.theme.subtle);
    if line.clicked() {
        ui.close();
    }
    line.clicked()
}

/// A line that is on or off, with what it does under its name.
pub fn choice(ui: &mut Ui, set: &Setter, on: bool, name: &str, about: Option<&str>) -> bool {
    let line = lines(ui, set, (on.then_some(icon::CHECK), None, set.theme.foreground), name, about, 0.0);
    line.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    line.clicked()
}

/// A line with its sign and a switch at its end. What it does is under the pointer.
pub fn turned(ui: &mut Ui, set: &Setter, on: bool, (mark, name): (char, &str), about: &str) -> bool {
    let line = lines(ui, set, (Some(mark), None, set.theme.foreground), name, None, SWITCH.x);
    line.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    let place = Rect::from_center_size(line.rect.right_center() - vec2(END + SWITCH.x / 2.0, 0.0), SWITCH);
    let way = crate::motion::turn(ui.ctx(), line.id, on);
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
    let ink = ink(ui, &pressed, set.theme);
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
    let ink = ink(ui, &pressed, set.theme);
    let mark = set.icon(mark, size, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput};

    #[test]
    fn a_line_says_what_is_painted_in_it() {
        let ctx = Context::default();
        Theme::install(&ctx);
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let ctx = ui.ctx().clone();
            let set = Setter { ctx: &ctx, theme: &Theme::of(&ctx), words: crate::words::Words::of("en") };
            back(ui, &set, "Move");
            choice(ui, &set, true, "Remove", Some("Its files stay"));
        });
        let update = output.platform_output.accesskit_update.take().expect("nothing is said");
        output.drop_without_applying_deltas();
        let said = |name: &str| update.nodes.iter().find(|(_, node)| node.label() == Some(name)).map(|(_, node)| node);
        assert!(said("Back, Move").is_some());
        assert_eq!(said("Remove").and_then(|node| node.description()), Some("Its files stay"));
    }
}
