//! The strip at the top of the panel: its tabs, what opens one more, and how the panel itself is shown.

use super::{Panel, Surface, Tabs, Wish, frame::LAUNCHER, site};
use crate::{
    app::{Order, View},
    menu, phone,
    sheet::{Look, Setter, icon_button, ink, press},
    texts::{CLOSE, CLOSE_NAMED, MENTION, REFRESH, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use egui::{
    Color32, Context, EventFilter, Galley, Id, Key, Modifiers, PointerButton, Pos2, Rect, Response, Role, ScrollArea,
    Sense, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, scroll_area::ScrollBarVisibility::AlwaysHidden, vec2,
};
use std::sync::Arc;

const HIDE_PANEL: Text = Text("Hide the panel", "Masquer le panneau");
const GROW_PANEL: Text = Text("Maximize the panel", "Agrandir le panneau");
const RESTORE_PANEL: Text = Text("Restore the panel", "Restaurer le panneau");
const FLOAT_PANEL: Text = Text("Float inside the app", "Afficher en popup dans l'application");
const DOCK_PANEL: Text = Text("Return to panel", "Ramener dans le panneau");
const CLOSE_OTHERS: Text = Text("Close others", "Fermer les autres");
const CLOSE_AFTER: Text = Text("Close to the right", "Fermer à droite");
const CLOSE_ALL: Text = Text("Close all", "Tout fermer");
const SCROLL_LEFT: Text = Text("Scroll the tabs left", "Faire défiler les onglets vers la gauche");
const SCROLL_RIGHT: Text = Text("Scroll the tabs right", "Faire défiler les onglets vers la droite");
const TAB: f32 = 30.0;
const APART: f32 = 4.0;
/// The widest one in front is, and what of it is not its name.
const NAMED: f32 = 168.0;
const AROUND: f32 = 58.0;
/// What each button of the strip takes.
const BUTTON: f32 = 34.0;
/// The line of the tabs, and what that of a surface adds under it.
pub(super) const STRIP: f32 = 45.0;
const HEAD: f32 = 34.0;
/// From this width on, the line of a surface is beside the tabs, with at least this much for it.
const ABREAST: f32 = 540.0;
const LEAST: f32 = 240.0;

pub fn tab_id(nth: usize) -> Id {
    Id::unique("tab").with(nth)
}

/// Where the parts of the strip are.
pub(super) struct Strip {
    pub all: Rect,
    /// The tabs and what opens one more.
    tabs: Rect,
    /// The line of the surface in front, if it has one.
    pub head: Option<Rect>,
}

impl Strip {
    /// Shares the top of the panel between the tabs and the line of the surface in front.
    pub fn new(view: &View, ctx: &Context, top: Rect, tabs: &Tabs, has_head: bool) -> Self {
        if phone::is_on(ctx) {
            // The door in the head of a phone names what is in front and leads to the others: there are no tabs.
            let (start, end) = (top.with_max_y(top.top()), top.with_max_y(top.top() + phone::HEAD));
            let head = has_head.then(|| end.shrink2(vec2(12.0, 7.0)));
            return Self { all: if has_head { end } else { start }, tabs: start, head };
        }
        let line = Rect::from_min_max(top.min + vec2(9.0, 7.0), pos2(top.right() - 9.0, top.top() + 39.0));
        let ends = line.right() - 3.0 * BUTTON;
        let is_file = matches!(tabs.front(), Some(Surface::File(_)));
        if !has_head {
            return Self { all: top.with_max_y(top.top() + STRIP), tabs: line.with_max_x(ends), head: None };
        }
        if top.width() < ABREAST || is_file {
            let head = line.translate(vec2(0.0, HEAD));
            return Self {
                all: top.with_max_y(top.top() + STRIP + HEAD),
                tabs: line.with_max_x(ends),
                head: Some(head),
            };
        }
        let wide = (0..tabs.surfaces.len()).map(|nth| wide(view, ctx, tabs, nth) + APART).sum::<f32>() + BUTTON;
        let end = (line.left() + wide).min(ends - LEAST);
        let head = Rect::from_min_max(pos2(end + 8.0, line.top()), pos2(ends, line.bottom()));
        Self { all: top.with_max_y(top.top() + STRIP), tabs: line.with_max_x(end), head: Some(head) }
    }
}

/// How wide a tab is: the one in front says its name.
fn wide(view: &View, ctx: &Context, tabs: &Tabs, nth: usize) -> f32 {
    if nth == tabs.at { label(view, ctx, &tabs.surfaces[nth]).1.size().x + AROUND } else { TAB }
}

/// The sign and the name of what is in front, which the door of a phone has.
pub fn front(view: &View, ctx: &Context, tabs: Option<&Tabs>) -> Option<(char, String)> {
    tabs.and_then(Tabs::front).map(|surface| site::named(ctx, surface, view))
}

/// The sign of a tab, its name as it is drawn, and all of that name.
fn label(view: &View, ctx: &Context, surface: &Surface) -> (char, Arc<Galley>, String) {
    let (mark, name) = site::named(ctx, surface, view);
    let format = Theme::text(Face::Medium, TEXT_META, view.set.theme.foreground);
    (mark, view.set.line(&name, format, NAMED - AROUND), name)
}

impl Panel {
    /// The tabs, then what opens one more, gives the panel all of the page and puts it away. Says which button opens one more.
    pub(super) fn strip(
        &mut self,
        ui: &mut Ui,
        view: &View,
        place: &Strip,
        tabs: &Tabs,
        orders: &mut Vec<Order>,
    ) -> Id {
        let (set, words) = (view.set, view.set.words);
        if phone::is_on(ui.ctx()) {
            if let Some(door) = ui.ctx().read_response(phone::door()) {
                self.switcher.show(&door, view, tabs, orders);
            }
            if place.head.is_some() {
                ui.painter().hline(place.all.x_range(), place.all.bottom() - 0.5, Theme::hairline(set.theme.border));
            }
            return phone::door();
        }
        let (middle, plus) = (place.tabs.center().y, Id::unique("one more panel"));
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
            let center = pos2(place.all.right() - 25.0 - nth as f32 * BUTTON, middle);
            if icon_button(ui, set, center, mark, if nth == 0 { 16.0 } else { 14.0 }, name, true) {
                orders.push(Order::Panel(wish));
            }
        }
        let line = place.all.shrink(1.0).x_range();
        ui.painter().hline(line, place.all.bottom() - 0.5, Theme::hairline(set.theme.border));
        let count = tabs.surfaces.len();
        let wanted = (0..count).map(|nth| wide(view, ui.ctx(), tabs, nth) + APART).sum::<f32>();
        let mut room = place.tabs.with_max_x(place.tabs.right() - BUTTON);
        let mut by = 0.0;
        if wanted > room.width() + 1.0 {
            // They do not all fit: a button at each end brings the others.
            let (left, right) = (room.left() + 16.0, room.right() - 16.0);
            for (x, mark, name, way) in [
                (left, icon::CHEVRON_LEFT, words.say(SCROLL_LEFT), 1.0),
                (right, icon::CHEVRON_RIGHT, words.say(SCROLL_RIGHT), -1.0),
            ] {
                if icon_button(ui, set, pos2(x, middle), mark, 14.0, name, true) {
                    by = way * (room.width() - 2.0 * BUTTON).max(TAB) * 0.8;
                }
            }
            room = room.shrink2(vec2(BUTTON, 0.0));
        }
        let front = (count, tabs.at);
        let comes = self.brought != Some(front);
        self.brought = Some(front);
        ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("tabs"), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(room.expand2(vec2(2.0, 4.0))));
            // The wheel of a mouse goes down, and there is only one way to go.
            ui.style_mut().always_scroll_the_only_direction = true;
            ScrollArea::horizontal().scroll_bar_visibility(AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = APART;
                    if by != 0.0 {
                        ui.scroll_with_delta(vec2(by, 0.0));
                    }
                    for (nth, surface) in tabs.surfaces.iter().enumerate() {
                        let place = tab(ui, view, surface, (nth, count), nth == tabs.at, orders);
                        if comes && nth == tabs.at {
                            ui.scroll_to_rect(place, None);
                        }
                    }
                    walk(ui, count);
                });
            });
        });
        let more = place.tabs.left() + wanted.min(place.tabs.width() - BUTTON) + 13.0;
        let more = menu::small(ui, set, plus, pos2(more, middle), icon::PLUS, words.say(LAUNCHER));
        self.switcher.show(&more, view, tabs, orders);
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

/// One in front says its name and can be closed there. Says where it is.
fn tab(
    ui: &mut Ui,
    view: &View,
    surface: &Surface,
    (nth, count): (usize, usize),
    front: bool,
    orders: &mut Vec<Order>,
) -> Rect {
    let (set, theme) = (view.set, view.set.theme);
    let (mark, label, name) = label(view, ui.ctx(), surface);
    let width = if front { label.size().x + AROUND } else { TAB };
    let (_, place) = ui.allocate_space(vec2(width, TAB));
    let id = tab_id(nth);
    let ground = if front { place.with_max_x(place.right() - 25.0) } else { place };
    if front {
        ui.painter().rect(place, 8, theme.lit(), Theme::hairline(theme.lit().blend(theme.border)), StrokeKind::Inside);
    }
    let pressed = press(ui, id, ground, &name, Look::Drawn, theme);
    if !front && pressed.hovered() {
        // At once, as the one in front is: the line of the tabs stands still while the page under it changes.
        let over = if pressed.is_pointer_button_down_on() { theme.active } else { theme.hover };
        ui.painter().rect_filled(ground, RADIUS_MD, over);
    }
    let ink = if front || pressed.hovered() { theme.foreground } else { theme.muted };
    let icon = set.icon(mark, 14.0, ink);
    let center = pos2(place.left() + 15.0, place.center().y);
    ui.painter().galley(center - icon.size() / 2.0, icon, ink);
    if pressed.clicked() && !front {
        orders.push(Order::Panel(Wish::Show(surface.clone())));
    }
    crate::pan::keeps(&pressed);
    if pressed.clicked_by(PointerButton::Middle) {
        orders.push(Order::Panel(Wish::Close(nth)));
    }
    menu::beside(ui, &pressed, |ui| around(ui, set, surface, (nth, count), orders));
    if front {
        ui.painter().galley(pos2(place.left() + 28.0, place.center().y - label.size().y / 2.0), label, ink);
        let close = pos2(place.right() - 14.0, place.center().y);
        let said = set.words.fill(CLOSE_NAMED, &name);
        let closes =
            press(ui, id.with("close"), Rect::from_center_size(close, vec2(20.0, 20.0)), &said, Look::Bare, theme);
        let icon = set.icon(icon::CLOSE, 12.0, theme.muted);
        ui.painter().galley(close - icon.size() / 2.0, icon, theme.muted);
        if closes.on_hover_text(said).clicked() {
            orders.push(Order::Panel(Wish::Close(nth)));
        }
    }
    // A file says where it is, whose name alone the tab has.
    pressed.on_hover_text(if let Surface::File(path) = surface { path } else { &name });
    place
}

/// A button of the line of a surface that says what it is, and ends there.
pub(super) fn worded(ui: &Ui, set: &Setter, id: Id, right: Pos2, (mark, said, opens): (char, &str, bool)) -> Response {
    let theme = set.theme;
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, Color32::PLACEHOLDER), f32::INFINITY);
    let wide = 8.0 + 14.0 + 6.0 + said.size().x + if opens { 19.0 } else { 0.0 } + 8.0;
    let place = Rect::from_min_max(right - vec2(wide, 14.0), right + vec2(0.0, 14.0));
    let pressed = press(ui, id, place, said.text(), Look::Bare, theme);
    let ink = ink(ui, &pressed, theme);
    let mut left = place.left() + 8.0;
    let chevron = opens.then(|| set.icon(icon::CHEVRON_DOWN, 13.0, ink));
    for part in [Some(set.icon(mark, 14.0, ink)), Some(said), chevron].into_iter().flatten() {
        let wide = part.size().x;
        ui.painter().galley(pos2(left, right.y - part.size().y / 2.0), part, ink);
        left += wide + 6.0;
    }
    pressed
}

/// What a surface holds, in words at the start of its line.
pub(super) fn holds(ui: &Ui, set: &Setter, head: Rect, right: f32, said: &str) {
    let format = Theme::text(Face::Text, TEXT_META, set.theme.muted);
    let line = set.line(said, format, (right - head.left() - 8.0).max(0.0));
    let place = Rect::from_min_size(pos2(head.left(), head.center().y - line.size().y / 2.0), line.size());
    let read = ui.interact(place, Id::unique("what it holds"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Heading, true, said));
    ui.painter().galley(place.min, line, set.theme.muted);
}

/// The button at the end of that line that reads all of it again.
pub(super) fn again(ui: &Ui, set: &Setter, head: Rect, key: &str, orders: &mut Vec<Order>) {
    let (at, name) = (pos2(head.right() - 16.0, head.center().y), set.words.say(REFRESH));
    if menu::small(ui, set, Id::unique("read again"), at, icon::REFRESH, name).clicked() {
        orders.push(Order::Panel(Wish::Flip(key.into())));
    }
}
