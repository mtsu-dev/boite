//! The small pieces of the list: its display options, its folds, and what it says when it is empty.

use super::{HEAD, Sidebar};
use crate::{
    app::Order,
    card::{self},
    menu,
    order::Card,
    sheet::{Look, Setter, press},
    texts::{ADD_PROJECT, DISPLAY, PROJECTS, RECENT, Text, WORKING_WORD},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Id, Rect, Response, Sense, Ui, pos2, vec2};

const GROUP_WORKING: Text = Text("Working conversations", "Conversations en cours");
const GROUP_IDLE: Text = Text("Inactive projects", "Projets inactifs");
const SHOW_DONE: Text = Text("Done conversations", "Conversations terminées");

impl Sidebar {
    /// The menu of what the list shows and how, under its button.
    pub fn options(&mut self, button: &Response, set: &Setter) {
        let categories = self.display().categories;
        let (words, display) = (set.words, &mut self.kept.display);
        menu::under(button, |ui| {
            menu::head(ui, set, words.say(VIEW));
            for (recent, name) in [(false, words.say(PROJECTS)), (true, words.say(RECENT))] {
                if menu::choice(ui, set, display.recent == recent, name, None) {
                    display.recent = recent;
                }
            }
            menu::rule(ui, set);
            menu::head(ui, set, words.say(SORT));
            for (own, name) in [(false, LATEST), (true, OWN)] {
                if menu::choice(ui, set, display.own_order == own, words.say(name), None) {
                    display.own_order = own;
                }
            }
            menu::rule(ui, set);
            menu::head(ui, set, words.say(DISPLAY));
            for (on, name, about) in [
                (&mut display.group_working, words.say(GROUP_WORKING), WORKING),
                (&mut display.done, words.say(SHOW_DONE), DONE),
            ] {
                option(ui, set, on, name, words.say(about));
            }
            // The categories stand where these would.
            if !categories {
                option(ui, set, &mut display.group_idle, words.say(GROUP_IDLE), words.say(IDLE));
            }
        });
    }
}

fn option(ui: &mut Ui, set: &Setter, on: &mut bool, name: &str, about: &str) {
    if menu::choice(ui, set, *on, name, Some(about)) {
        *on = !*on;
    }
}

const VIEW: Text = Text("View", "Vue");
const SORT: Text = Text("Sort projects by", "Trier les projets par");
const LATEST: Text = Text("Latest activity", "Dernière activité");
const OWN: Text = Text("Own order", "Ordre personnel");
const WORKING: Text = Text("Folds the conversations at work", "Replie les conversations au travail");
const DONE: Text = Text("Shows the conversations marked done", "Affiche les conversations marquées terminées");
const IDLE: Text = Text("Folds the projects at rest", "Replie les projets au repos");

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
pub(super) fn fold(ui: &Ui, set: &Setter, id: Id, place: Rect, open: bool, name: &str) -> bool {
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
