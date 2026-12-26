//! The small pieces of the list: its folds, and what it says when it is empty.

use super::HEAD;
use crate::{
    app::Order,
    card,
    order::Card,
    sheet::{Look, Setter, press},
    texts::{ADD_PROJECT, Text, WORKING_WORD},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Id, Rect, Sense, Ui, pos2, vec2};

pub(super) const GROUP_WORKING: Text = Text("Working conversations", "Conversations en cours");

/// How many are at work, on a line of its own that shows them or not.
pub(super) fn works(ui: &Ui, set: &Setter, (card, count): (&Card, usize), place: Rect, open: bool) -> bool {
    let (theme, middle) = (set.theme, place.center().y);
    let said = format!("{} {count}", set.words.say(WORKING_WORD));
    let pressed = press(ui, Id::unique(("works", card.project)), place, &said, Look::Bare, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
    let ink = if open { theme.foreground } else { theme.suggestion };
    card::ring(ui, theme, pos2(place.left() + 14.0, middle));
    let [name, count] = [set.words.say(WORKING_WORD).to_string(), count.to_string()]
        .map(|text| set.line(text, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY));
    ui.painter().galley(pos2(place.left() + 31.0, middle - name.size().y / 2.0), name, ink);
    ui.painter().galley(pos2(place.right() - 11.0 - count.size().x, middle - count.size().y / 2.0), count, ink);
    pressed.clicked()
}

/// A line that says how many there are, and shows them or not.
pub fn fold(ui: &Ui, set: &Setter, id: Id, place: Rect, open: bool, name: &str) -> bool {
    let theme = set.theme;
    let pressed = press(ui, id, place, name, Look::Bare, theme);
    let ink = if pressed.hovered() { theme.foreground } else { theme.suggestion };
    let chevron = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 14.0, ink);
    let name = set.line(name, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY);
    let middle = place.center().y;
    ui.painter().galley(pos2(place.left() + 8.0, middle - chevron.size().y / 2.0), chevron, ink);
    ui.painter().galley(pos2(place.left() + 29.0, middle - name.size().y / 2.0), name, ink);
    pressed.clicked()
}

/// The name of the lines that follow.
pub(super) fn title(ui: &Ui, set: &Setter, place: Rect, name: String) {
    let said = set.line(name, Theme::text(Face::Text, TEXT_META, set.theme.suggestion), f32::INFINITY);
    let at = pos2(place.left() + 10.0, place.center().y - said.size().y / 2.0);
    ui.painter().galley(at, said, set.theme.suggestion);
}

/// The way to a first project.
pub(super) fn first(ui: &mut Ui, set: &Setter, orders: &mut Vec<Order>) {
    let theme = set.theme;
    let place = ui.allocate_response(vec2(ui.available_width(), HEAD), Sense::hover()).rect;
    let pressed = press(ui, Id::unique("first project"), place, set.words.say(ADD_PROJECT), Look::Drawn, theme);
    ui.painter().rect_filled(place, RADIUS_LG, if pressed.hovered() { theme.surface_2 } else { theme.card });
    let mark = set.icon(icon::FOLDER_PLUS, 16.0, theme.foreground);
    let name =
        set.line(set.words.say(ADD_PROJECT), Theme::text(Face::Text, TEXT_BODY, theme.foreground), f32::INFINITY);
    ui.painter().galley(pos2(place.left() + 12.0, place.center().y - mark.size().y / 2.0), mark, theme.foreground);
    ui.painter().galley(pos2(place.left() + 38.0, place.center().y - name.size().y / 2.0), name, theme.foreground);
    if pressed.clicked() {
        orders.push(Order::Browse(None));
    }
}
