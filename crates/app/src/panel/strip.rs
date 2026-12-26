//! The strip at the top of the panel: its tabs, what opens one more, and how the panel itself is shown.

use super::{Panel, Surface, Tabs, Wish, frame::LAUNCHER};
use crate::{
    app::{Order, View},
    menu,
    sheet::{Look, Setter, icon_button, press},
    texts::{CLOSE, CLOSE_NAMED, MENTION, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use egui::{
    EventFilter, Id, Key, Modifiers, PointerButton, Rect, ScrollArea, StrokeKind, Ui, UiBuilder, pos2,
    scroll_area::ScrollBarVisibility::AlwaysHidden, vec2,
};

const HIDE_PANEL: Text = Text("Hide the panel", "Masquer le panneau");
const GROW_PANEL: Text = Text("Expand the panel", "Agrandir le panneau");
const RESTORE_PANEL: Text = Text("Restore the panel", "Restaurer le panneau");
const FLOAT_PANEL: Text = Text("Float inside the app", "Afficher en popup dans l'application");
const DOCK_PANEL: Text = Text("Return to panel", "Ramener dans le panneau");
const CLOSE_OTHERS: Text = Text("Close others", "Fermer les autres");
const CLOSE_AFTER: Text = Text("Close to the right", "Fermer à droite");
const CLOSE_ALL: Text = Text("Close all", "Tout fermer");
const TAB: f32 = 32.0;
const NAMED: f32 = 168.0;

pub fn tab_id(nth: usize) -> Id {
    Id::unique("tab").with(nth)
}

impl Panel {
    /// The tabs, then what opens one more, gives the panel all of the page and puts it away. Says which button opens one more.
    pub(super) fn strip(&mut self, ui: &mut Ui, view: &View, place: Rect, tabs: &Tabs, orders: &mut Vec<Order>) -> Id {
        let (set, words) = (view.set, view.set.words);
        let (middle, plus) = (place.center().y, Id::unique("one more panel"));
        let grow =
            if self.grown { (icon::SHRINK, words.say(RESTORE_PANEL)) } else { (icon::LARGER, words.say(GROW_PANEL)) };
        let float =
            if self.float.on { (icon::DOCK, words.say(DOCK_PANEL)) } else { (icon::FLOAT, words.say(FLOAT_PANEL)) };
        let ends = [
            (icon::SIDE_CLOSE, words.say(HIDE_PANEL), Wish::Toggle),
            (grow.0, grow.1, Wish::Grow),
            (float.0, float.1, Wish::Float),
        ];
        for (nth, (mark, name, wish)) in ends.into_iter().enumerate() {
            if icon_button(ui, set, pos2(place.right() - 24.0 - nth as f32 * 34.0, middle), mark, 16.0, name, true) {
                orders.push(Order::Panel(wish));
            }
        }
        ui.painter().hline(place.shrink(1.0).x_range(), place.bottom() - 0.5, Theme::hairline(set.theme.border));
        let room = Rect::from_min_max(place.min + vec2(8.0, 6.0), pos2(place.right() - 112.0, place.bottom() - 6.0));
        ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("tabs"), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(room.expand2(vec2(2.0, 4.0))));
            ScrollArea::horizontal().scroll_bar_visibility(AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (nth, surface) in tabs.surfaces.iter().enumerate() {
                        tab(ui, view, surface, (nth, tabs.surfaces.len()), nth == tabs.at, orders);
                    }
                    walk(ui, tabs.surfaces.len());
                    let (_, more) = ui.allocate_space(vec2(TAB, TAB));
                    let more = menu::small(ui, set, plus, more.center(), icon::PLUS, words.say(LAUNCHER));
                    self.switcher.show(&more, view, tabs, orders);
                });
            });
        });
        plus
    }
}

/// The arrows go from one tab to the next, and from the last to the first.
fn walk(ui: &Ui, count: usize) {
    let Some(at) = (0..count).find(|nth| ui.memory(|memory| memory.has_focus(tab_id(*nth)))) else { return };
    let keeps = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(tab_id(at), keeps));
    let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    for (key, by) in [(Key::ArrowRight, 1), (Key::ArrowLeft, count - 1)] {
        if pressed(key) {
            ui.memory_mut(|memory| memory.request_focus(tab_id((at + by) % count)));
        }
    }
}

/// The ways to close a tab and those around it. A file can be told to the agent too.
fn around(ui: &mut Ui, set: &Setter, surface: &Surface, (nth, count): (usize, usize), orders: &mut Vec<Order>) {
    let words = set.words;
    if let Surface::File(path) = surface {
        if menu::item(ui, set, icon::AT, words.say(MENTION)) {
            orders.push(Order::Mention(path.clone()));
        }
        menu::rule(ui, set);
    }
    let ways = [
        (icon::CLOSE, words.say(CLOSE), Wish::Close(nth), true),
        (icon::LIST_X, words.say(CLOSE_OTHERS), Wish::Others(nth), count > 1),
        (icon::TO_END, words.say(CLOSE_AFTER), Wish::After(nth), nth + 1 < count),
    ];
    for (mark, name, wish, on) in ways {
        ui.add_enabled_ui(on, |ui| {
            if menu::item(ui, set, mark, name) {
                orders.push(Order::Panel(wish));
            }
        });
    }
    menu::rule(ui, set);
    if menu::item(ui, set, icon::SQUARE_X, words.say(CLOSE_ALL)) {
        orders.push(Order::Panel(Wish::All));
    }
}

/// One in front says its name and can be closed there.
fn tab(
    ui: &mut Ui,
    view: &View,
    surface: &Surface,
    (nth, count): (usize, usize),
    front: bool,
    orders: &mut Vec<Order>,
) {
    let (set, theme) = (view.set, view.set.theme);
    let (mark, name, _) = surface.card(set.words);
    let label = set.line(&name, Theme::text(Face::Medium, TEXT_META, theme.foreground), NAMED - 62.0);
    let width = if front { label.size().x + 62.0 } else { TAB };
    let (_, place) = ui.allocate_space(vec2(width, TAB));
    let id = tab_id(nth);
    let ground = if front { place.with_max_x(place.right() - 28.0) } else { place };
    if front {
        ui.painter().rect(place, 8, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
    }
    let pressed = press(ui, id, ground, &name, if front { Look::Drawn } else { Look::Bare }, theme);
    let ink = if front { theme.foreground } else { theme.muted };
    let icon = set.icon(mark, 16.0, ink);
    ui.painter().galley(pos2(place.left() + 8.0, place.center().y - icon.size().y / 2.0), icon, ink);
    if pressed.clicked() && !front {
        orders.push(Order::Panel(Wish::Show(surface.clone())));
    }
    if pressed.clicked_by(PointerButton::Middle) {
        orders.push(Order::Panel(Wish::Close(nth)));
    }
    menu::beside(ui, &pressed, |ui| around(ui, set, surface, (nth, count), orders));
    if front {
        ui.painter().galley(pos2(place.left() + 30.0, place.center().y - label.size().y / 2.0), label, ink);
        let close = pos2(place.right() - 15.0, place.center().y);
        let name = set.words.fill(CLOSE_NAMED, &name);
        let closes =
            press(ui, id.with("close"), Rect::from_center_size(close, vec2(22.0, 22.0)), &name, Look::Bare, theme);
        let icon = set.icon(icon::CLOSE, 12.0, theme.muted);
        ui.painter().galley(close - icon.size() / 2.0, icon, theme.muted);
        if closes.on_hover_text(name).clicked() {
            orders.push(Order::Panel(Wish::Close(nth)));
        }
    } else {
        pressed.on_hover_text(name);
    }
}
