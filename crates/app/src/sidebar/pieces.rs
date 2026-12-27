//! The small pieces of the list: its folds, and what it says when it is empty.

use crate::{
    app::{Order, View},
    ask::Ask,
    cut,
    phrases::Counted,
    sheet::{Look, Setter, press, spinner},
    texts::{ADD_PROJECT, ARCHIVED_ONES, DONE_ONES, RETRY, Text},
    theme::{Face, Ground, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Id, Rect, Sense, Ui, UiBuilder, pos2, vec2};

pub(super) const GROUP_WORKING: Text = Text("Working conversations", "Conversations en cours");

pub(super) const NO_CONVERSATION: Text = Text("No conversation yet.", "Aucune conversation pour le moment.");
pub(super) const NO_ACTIVE: Text = Text("No conversations need attention.", "Aucune conversation à traiter.");
const NO_PROJECT: Text = Text("No project yet.", "Aucun projet pour le moment.");
const UNLISTED: Text =
    Text("Could not load all conversations from {}.", "Impossible de charger toutes les conversations de {}.");
const LOADING: Text = Text("Loading projects", "Chargement des projets");

/// How deep the lines melt into the two ends of the list, and how much is gone at each part of the lower one.
const TOP: f32 = 10.0;
const FOOT: f32 = 34.0;
const MELTS: [(f32, f32); 5] = [(1.0, 0.0), (0.7, 0.28), (0.4, 0.66), (0.14, 0.92), (0.0, 1.0)];

/// The day of the lines that follow.
pub(super) fn title(ui: &Ui, set: &Setter, place: Rect, name: String) {
    let said = set.line(name, Theme::text(Face::Title, TEXT_META, set.theme.muted), f32::INFINITY);
    let at = pos2(place.left() + 10.0, place.top() + 22.0 - said.size().y / 2.0);
    ui.painter().galley(at, said, set.theme.muted);
}

/// The name of a part of a card, over its lines: its sign, and how many it has.
pub(super) fn label(ui: &Ui, set: &Setter, place: Rect, (what, count): (Counted, usize)) {
    let (theme, middle) = (set.theme, place.top() + 22.0);
    let (sign, ink, name) = match what {
        Counted::Done => (icon::CHECKS, theme.success, DONE_ONES),
        _ => (icon::ARCHIVE, theme.subtle, ARCHIVED_ONES),
    };
    ui.painter().hline(place.x_range(), place.top() + 4.5, Theme::hairline(theme.border));
    let sign = set.icon(sign, 11.0, ink);
    ui.painter().galley(pos2(place.left() + 14.0, middle) - sign.size() / 2.0, sign, ink);
    let text = |text: String| set.line(text, Theme::text(Face::Medium, TEXT_META, theme.subtle), f32::INFINITY);
    let (name, count) = (text(set.words.say(name).into()), text(count.to_string()));
    ui.painter().galley(pos2(place.left() + 31.0, middle - name.size().y / 2.0), name, theme.subtle);
    ui.painter().galley(
        pos2(place.right() - 10.0 - count.size().x, middle - count.size().y / 2.0),
        count,
        theme.subtle,
    );
}

/// What a part of the list says when it has nothing.
pub(super) fn nothing(ui: &Ui, set: &Setter, place: Rect, said: &str) {
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.muted), place.width() - 20.0);
    let at = pos2(place.left() + 10.0, place.center().y - said.size().y / 2.0);
    ui.painter().galley(at, said, set.theme.muted);
}

/// The way to a first project, or that they are on their way.
pub(super) fn first(ui: &mut Ui, set: &Setter, connected: bool, orders: &mut Vec<Order>) {
    let (theme, words) = (set.theme, set.words);
    let place = ui.allocate_response(vec2(ui.available_width(), 114.0), Sense::hover()).rect;
    let (middle, top) = (place.center().x, place.top() + 28.0);
    let said = words.say(if connected { NO_PROJECT } else { LOADING });
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, theme.subtle), place.width() - 24.0);
    if !connected {
        spinner(ui, pos2(middle, top + 8.0), 7.0, theme.accent);
        ui.painter().galley(pos2(middle - said.size().x / 2.0, top + 26.0), said, theme.subtle);
        return;
    }
    ui.painter().galley(pos2(middle - said.size().x / 2.0, top), said, theme.subtle);
    let name = |ink| set.line(words.say(ADD_PROJECT), Theme::text(Face::Text, TEXT_BODY, ink), f32::INFINITY);
    let wide = name(theme.muted).size().x + 22.0;
    let button = Rect::from_min_size(pos2(middle - wide / 2.0 - 12.0, top + 28.0), vec2(wide + 24.0, 32.0));
    let pressed = press(ui, Id::unique("first project"), button, words.say(ADD_PROJECT), Look::Bare, theme);
    let ink = if pressed.hovered() { theme.foreground } else { theme.muted };
    let (mark, name, left) = (set.icon(icon::FOLDER_PLUS, 16.0, ink), name(ink), button.left() + 12.0);
    ui.painter().galley(pos2(left, button.center().y - mark.size().y / 2.0), mark, ink);
    ui.painter().galley(pos2(left + 22.0, button.center().y - name.size().y / 2.0), name, ink);
    if pressed.clicked() {
        orders.push(Order::Browse(None));
    }
}

/// Says that the conversations of a machine could not be read, over its own, and asks for them again.
pub(super) fn unlisted(ui: &mut Ui, view: &View, all: bool, orders: &mut Vec<Order>) {
    if !view.store.unlisted || !view.store.connected {
        return;
    }
    let (set, theme) = (view.set, view.set.theme);
    let text = |said: &str, width| set.text(said, Theme::text(Face::Text, TEXT_META, theme.foreground), width);
    let wide = ui.available_width();
    let said = text(&set.words.fill(UNLISTED, view.machines.name(view.seat)), wide - 16.0);
    let retry = set.words.say(RETRY);
    let does = text(retry, f32::INFINITY);
    let place = ui.allocate_response(vec2(wide, said.size().y + 64.0), Sense::hover()).rect.shrink2(vec2(0.0, 8.0));
    ui.painter().rect_filled(place, RADIUS_SM, theme.surface_2);
    let words = Rect::from_min_size(place.min + vec2(8.0, 8.0), said.size());
    ui.new_child(UiBuilder::new().max_rect(words)).add(egui::Label::new(said).selectable(false));
    let button = Rect::from_min_size(pos2(place.left() + 8.0, words.bottom() + 4.0), vec2(does.size().x + 20.0, 28.0));
    let pressed = press(ui, ui.unique_id().with(("retry the list", view.seat)), button, retry, Look::Bare, theme);
    ui.painter().galley(button.center() - does.size() / 2.0, does, theme.foreground);
    if pressed.clicked() {
        orders.push(Order::Ask(Ask::list(all)));
    }
}

/// Lets the lines melt into both ends of the list, as long as there are more of them there. The numbers are
/// how far it goes on above and below.
pub(super) fn melts(ui: &Ui, theme: &Theme, area: Rect, (above, below): (f32, f32)) {
    let ground = |y: f32| theme.seen(ui.ctx(), Ground::Frame, pos2(area.center().x, y));
    let strip = |from: f32, to: f32, [one, other]: [f32; 2]| {
        let [top, bottom] = [(from, one), (to, other)].map(|(y, share)| ground(y).gamma_multiply(share));
        cut::veil(ui, Rect::from_x_y_ranges(area.x_range(), from..=to), [top, top, bottom, bottom]);
    };
    if above > 0.0 {
        strip(area.top(), area.top() + TOP, [1.0, 0.0]);
    }
    if below > 1.0 {
        // Most of it is gone by the middle, and all of it at the edge.
        for pair in MELTS.windows(2) {
            let at = |share: f32| area.bottom() - FOOT * share;
            strip(at(pair[0].0), at(pair[1].0), [pair[0].1, pair[1].1]);
        }
    }
}
