//! Where the panel stands beside the page, how it comes and goes, its tabs and what a new one can show.

use super::{Asks, BESIDE, LEAST, Layout, Panel, Surface, Tabs, WIDE, Wish};
use crate::{
    app::{Order, View},
    edge::{Pull, pull},
    link::Link,
    motion::glide,
    sheet::{Look, icon_button, press},
    terminal,
    texts::Text,
    theme::{FRAME_GAP, Face, RADIUS_LG, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::ThreadId;
use egui::{
    Area, Context, Id, Key, Modifiers, PointerButton, Rect, ScrollArea, Sense, StrokeKind, Ui, UiBuilder, Vec2, lerp,
    pos2, scroll_area::ScrollBarVisibility::AlwaysHidden, vec2,
};

const CLOSE_TAB: Text = Text("Close {}", "Fermer {}");
const HIDE_PANEL: Text = Text("Hide the panel", "Masquer le panneau");
const GROW_PANEL: Text = Text("Expand the panel", "Agrandir le panneau");
const RESTORE_PANEL: Text = Text("Restore the panel", "Restaurer le panneau");
const RESIZE_PANEL: Text = Text(
    "Resize the panel. Double-click for the default width",
    "Redimensionner le panneau. Double-clic pour la largeur par défaut",
);
const LAUNCHER: Text = Text("Open a panel", "Ouvrir un panneau");
const STRIP: f32 = 44.0;
const TAB: f32 = 32.0;
const NAMED: f32 = 168.0;
const TILE: Vec2 = vec2(122.0, 84.0);

/// Where the page and the panel stand in this frame.
pub struct Place {
    /// The ground of the conversation, and the room it is laid in: that of the end of the motion.
    pub page: Rect,
    pub laid: Rect,
    /// The ground of the panel, and how wide it is once it is still.
    panel: Option<(Rect, f32)>,
    over: bool,
}

impl Place {
    /// A panel over the page leaves the box under this, for the person to go on writing.
    pub fn leave(&mut self, box_top: f32) {
        if let Some((ground, _)) =
            self.panel.as_mut().filter(|(ground, _)| self.over && ground.width() < self.page.width())
        {
            ground.max.y = ground.max.y.min(box_top - FRAME_GAP);
        }
    }

    /// Whether nothing of the conversation can be seen.
    pub fn covers(&self) -> bool {
        self.panel.is_some_and(|(ground, _)| ground.contains_rect(self.page))
    }
}

impl Panel {
    /// Gives the panel its side of the page. A conversation without one has all of it.
    pub fn place(&mut self, ctx: &Context, layout: &Layout, thread: Option<ThreadId>, page: Rect) -> Place {
        if thread != self.thread {
            *self = Self { thread, ..Self::default() };
        }
        let id = Id::unique("panel").with(thread);
        let open = thread.is_some_and(|thread| layout.is_open(thread));
        let share = glide(ctx, id.with("open"), f32::from(u8::from(open)));
        if share == 0.0 {
            (self.asked, self.grown, self.over) = (None, false, false);
            self.panes.clear();
            return Place { page, laid: page, panel: None, over: false };
        }
        let over = page.width() < LEAST + FRAME_GAP + BESIDE;
        self.over = over;
        let most = if over { page.width() } else { page.width() - FRAME_GAP - BESIDE };
        let wide = layout.wide.max(LEAST).min(most);
        let grown = glide(ctx, id.with("grown"), f32::from(u8::from(self.grown)));
        let left = |wide: f32| lerp(page.right() + FRAME_GAP..=page.right() - wide, share);
        let width = lerp(wide..=page.width(), grown);
        let ground = Rect::from_min_size(pos2(left(width), page.top()), vec2(width, page.height()));
        let card = if over { page } else { page.with_max_x(left(wide) - FRAME_GAP) };
        let last = if open && !over { page.width() - wide - FRAME_GAP } else { page.width() };
        let still = share == 1.0 || over;
        let laid = if still { card } else { Rect::from_center_size(card.center(), vec2(last, page.height())) };
        let wide = if self.grown { page.width() } else { wide };
        Place { page: card, laid, panel: Some((ground, wide)), over }
    }

    /// Draws it, once the page is. Says whether its width was changed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        link: &Link,
        layout: &mut Layout,
        place: &Place,
        orders: &mut Vec<Order>,
    ) -> bool {
        let (Some((ground, wide)), Some(thread)) = (place.panel, self.thread) else {
            return false;
        };
        let mut inside = |ui: &mut Ui| {
            let theme = view.set.theme;
            if place.over {
                ui.painter().add(theme.shadow().as_shape(ground, RADIUS_LG));
            }
            ui.painter().rect_filled(ground, RADIUS_LG, theme.background);
            ui.painter().rect_stroke(ground, RADIUS_LG, Theme::hairline(theme.frame_edge), StrokeKind::Inside);
            let called = std::mem::take(&mut self.called);
            let changed = !self.grown && handle(ui, view, ground, layout, place);
            let tabs = layout.tabs(thread).cloned().unwrap_or_default();
            let still = Rect::from_min_size(ground.min, vec2(wide, ground.height()));
            strip(ui, view, still.with_max_y(ground.top() + STRIP), (&tabs, self.grown), orders);
            let body = Rect::from_min_max(ground.min + vec2(1.0, STRIP), still.max - vec2(1.0, 1.0));
            let salt = tabs.front().map(|front| front.card(view.set.words).1);
            ui.scope_builder(UiBuilder::new().max_rect(body).id_salt(salt), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(body).intersect(ground));
                match tabs.front() {
                    Some(front) => self.surface(ui, view, link, (thread, front), orders),
                    None => launcher(ui, view, called, orders),
                }
            });
            changed
        };
        if !place.over {
            return inside(ui);
        }
        let area = Area::new(Id::unique("panel over")).order(egui::Order::Middle).constrain(false).fade_in(false);
        let shown = area.fixed_pos(ground.min).show(ui.ctx(), |ui| {
            ui.set_min_size(ground.size());
            inside(ui)
        });
        shown.inner
    }

    fn surface(
        &mut self,
        ui: &mut Ui,
        view: &View,
        link: &Link,
        (thread, of): (ThreadId, &Surface),
        orders: &mut Vec<Order>,
    ) {
        if !self.panes.iter().any(|(surface, _)| surface == of) {
            self.panes.push((of.clone(), of.pane()));
        }
        let Some((_, pane)) = self.panes.iter_mut().find(|(surface, _)| surface == of) else {
            return;
        };
        if self.asked.as_ref() != Some(of) {
            self.asked = Some(of.clone());
            pane.ask(&Asks { link, store: view.store, thread, of });
        }
        pane.show(ui, view, orders);
    }
}

/// The edge that makes the panel wider, by the pointer or by the arrows.
fn handle(ui: &Ui, view: &View, ground: Rect, layout: &mut Layout, place: &Place) -> bool {
    let grip =
        Rect::from_center_size(ground.left_center() - vec2(FRAME_GAP / 2.0, 0.0), vec2(FRAME_GAP, ground.height()));
    let name = view.set.words.say(RESIZE_PANEL);
    let Pull { by, back, done } = pull(ui, view.set.theme, Id::unique("panel edge"), grip, name);
    if back {
        layout.wide = WIDE;
    } else if by != 0.0 {
        // From what is seen, which a small window makes narrower than what was asked.
        let most = if place.over { place.page.width() } else { ground.width() + place.page.width() - BESIDE };
        layout.wide = (ground.width() + by).min(most).max(LEAST);
    }
    done
}

/// The tabs, then what opens one more, gives the panel all of the page and puts it away.
fn strip(ui: &mut Ui, view: &View, place: Rect, (tabs, grown): (&Tabs, bool), orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let middle = place.center().y;
    let grow = if grown { (icon::SHRINK, words.say(RESTORE_PANEL)) } else { (icon::LARGER, words.say(GROW_PANEL)) };
    let ends = [(icon::SIDE_CLOSE, words.say(HIDE_PANEL), Wish::Toggle), (grow.0, grow.1, Wish::Grow)];
    for (nth, (mark, name, wish)) in ends.into_iter().enumerate() {
        if icon_button(ui, set, pos2(place.right() - 24.0 - nth as f32 * 34.0, middle), mark, 16.0, name, true) {
            orders.push(Order::Panel(wish));
        }
    }
    ui.painter().hline(place.shrink(1.0).x_range(), place.bottom() - 0.5, Theme::hairline(set.theme.border));
    let room = Rect::from_min_max(place.min + vec2(8.0, 6.0), pos2(place.right() - 78.0, place.bottom() - 6.0));
    ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("tabs"), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(room.expand2(vec2(2.0, 4.0))));
        ScrollArea::horizontal().scroll_bar_visibility(AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (nth, surface) in tabs.surfaces.iter().enumerate() {
                    tab(ui, view, surface, nth, nth == tabs.at, orders);
                }
                let (_, more) = ui.allocate_space(vec2(TAB, TAB));
                if icon_button(ui, set, more.center(), icon::PLUS, 16.0, words.say(LAUNCHER), true) {
                    orders.push(Order::Panel(Wish::Launch));
                }
            });
        });
    });
}

/// One in front says its name and can be closed there.
fn tab(ui: &mut Ui, view: &View, surface: &Surface, nth: usize, front: bool, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let (mark, name, _) = surface.card(set.words);
    let label = set.line(&name, Theme::text(Face::Medium, TEXT_META, theme.foreground), NAMED - 62.0);
    let width = if front { label.size().x + 62.0 } else { TAB };
    let (_, place) = ui.allocate_space(vec2(width, TAB));
    let id = Id::unique("tab").with(nth);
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
    if front {
        ui.painter().galley(pos2(place.left() + 30.0, place.center().y - label.size().y / 2.0), label, ink);
        let close = pos2(place.right() - 15.0, place.center().y);
        let name = set.words.fill(CLOSE_TAB, &name);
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

/// The surfaces there are, each a tile with the letter that opens it.
fn launcher(ui: &mut Ui, view: &View, called: bool, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let id = Id::unique("launcher");
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let from = ui.max_rect().min + vec2(16.0, 14.0);
        let title =
            set.line(set.words.say(LAUNCHER), Theme::text(Face::Title, TEXT_TITLE, theme.foreground), f32::INFINITY);
        let held = ui.interact(Rect::from_min_size(from, title.size()), id, Sense::focusable_noninteractive());
        held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, set.words.say(LAUNCHER)));
        if called {
            held.request_focus();
        }
        ui.painter().galley(from, title, theme.foreground);
        let across = ((ui.available_width() - 24.0) / (TILE.x + 8.0)).floor().max(1.0) as usize;
        let top = from.y + 38.0;
        let surfaces = Surface::OFFERED.iter().map(|one| (one.card(set.words), Order::Panel(Wish::Show(one.clone()))));
        let shells = (icon::TERMINAL, "Terminal".to_string(), None);
        let tiles = surfaces.chain([(shells, Order::Terminal(terminal::Wish::Toggle))]);
        for (nth, (card, order)) in tiles.enumerate() {
            let at = vec2((nth % across) as f32 * (TILE.x + 8.0), (nth / across) as f32 * (TILE.y + 8.0));
            if tile(ui, view, Rect::from_min_size(pos2(from.x, top) + at, TILE), card) {
                orders.push(order);
            }
        }
        let tall = (Surface::OFFERED.len() + 1).div_ceil(across) as f32 * (TILE.y + 8.0);
        ui.set_height(top + tall - ui.max_rect().top());
    });
}

fn tile(ui: &Ui, view: &View, place: Rect, (mark, name, key): (char, String, Option<Key>)) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let letter = key.map(Key::name);
    let pressed = press(ui, Id::unique("tile").with(&name), place, &name, Look::Outline, theme);
    let ink = if pressed.hovered() { theme.foreground } else { theme.muted };
    let icon = set.icon(mark, 22.0, ink);
    ui.painter().galley(pos2(place.center().x, place.top() + 32.0) - icon.size() / 2.0, icon, ink);
    let label = set.line(&name, Theme::text(Face::Medium, TEXT_META, theme.foreground), place.width() - 8.0);
    ui.painter().galley(pos2(place.center().x - label.size().x / 2.0, place.top() + 54.0), label, ink);
    if let Some(letter) = letter {
        let sign = set.line(letter, Theme::text(Face::Medium, TEXT_BODY - 2.0, theme.faint), 20.0);
        ui.painter().galley(pos2(place.right() - 8.0 - sign.size().x, place.top() + 5.0), sign, theme.faint);
    }
    // A letter that is written somewhere is not for the tiles.
    let typed = !ui.ctx().text_edit_focused()
        && key.is_some_and(|key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)));
    pressed.on_hover_text(set.words.open_card(&name, letter)).clicked() || typed
}
