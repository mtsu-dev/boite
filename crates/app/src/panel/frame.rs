//! Where the panel stands beside the page, how it comes and goes, its tabs and what a new one can show.

use super::{
    Asks, BESIDE, LEAST, Layout, Pane, Panel, Surface, Switcher, Tabs, Wish,
    apps::{HEADING, PINNED, opens},
    strip::{STRIP, Strip, tab_id},
};
use crate::{
    app::{Order, View},
    edge::{Pull, pull},
    habits::Control,
    link::Link,
    lit, menu,
    motion::{Arrival, arrive, glide},
    phone,
    sheet::{Look, press},
    store::Store,
    terminal,
    texts::Text,
    theme::{FRAME_GAP, Face, Ground, RADIUS_LG, RADIUS_MD, TEXT_META, Theme, icon},
    words::Words,
};
use api::ThreadId;
use egui::{
    Align, Area, Context, Id, Key, Modifiers, Rect, Response, Role, ScrollArea, Sense, Shape, StrokeKind, Ui,
    UiBuilder, Vec2, lerp, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

const RESIZE_PANEL: Text = Text(
    "Resize the panel. Double-click for the default width",
    "Redimensionner le panneau. Double-clic pour la largeur par défaut",
);
pub const LAUNCHER: Text = Text("Open a panel", "Ouvrir un panneau");
const TILE: Vec2 = vec2(116.0, 84.0);
/// A window this narrow has it over the conversation, whatever the list leaves.
const NARROW: f32 = 980.0;
/// How far from its place a page begins that takes the place of another.
const SIDE: f32 = 8.0;

/// The page in front, or the launcher, and since when it is.
pub(super) struct Turned {
    front: Option<Surface>,
    thread: Option<ThreadId>,
    since: f64,
    side: f32,
    /// The last pass it was drawn in.
    pass: u64,
}

/// Where the page and the panel stand in this frame.
pub struct Place {
    /// The ground of the conversation, and the room it is laid in: that of the end of the motion.
    pub page: Rect,
    pub laid: Rect,
    /// The ground of the panel, and how wide it is once it is still.
    panel: Option<(Rect, f32)>,
    over: bool,
    /// It floats, and how much of it shows while it goes away.
    floats: Option<f32>,
}

impl Place {
    /// A panel over the page leaves the box under this, for the person to go on writing.
    pub fn leave(&mut self, box_top: f32) {
        let lies = self.over && self.floats.is_none();
        if let Some((ground, _)) = self.panel.as_mut().filter(|(ground, _)| lies && ground.width() < self.page.width())
        {
            ground.max.y = ground.max.y.min(box_top - FRAME_GAP);
        }
    }

    /// Where the panel is, once it is there.
    pub fn ground(&self) -> Option<Rect> {
        self.panel.map(|(ground, _)| ground)
    }

    /// Whether nothing of the conversation can be seen.
    pub fn covers(&self) -> bool {
        self.panel.is_some_and(|(ground, _)| ground.contains_rect(self.page))
    }
}

/// The sides of a mochi over the one in front, which a phone has no doors to. Says how tall they are.
fn sides(ui: &Ui, view: &View, place: Rect, front: &Surface, orders: &mut Vec<Order>) -> f32 {
    let (set, theme) = (view.set, view.set.theme);
    let all = [Surface::Desk, Surface::Browser, Surface::Card];
    if !all.contains(front) {
        return 0.0;
    }
    let mut left = pos2(place.left() + 16.0, place.top() + 8.0);
    for (nth, surface) in all.into_iter().enumerate() {
        let on = surface == *front;
        let (mark, name) = surface.door(set.words);
        let ink = if on { theme.foreground } else { theme.muted };
        let (mark, word) =
            (set.icon(mark, 14.0, ink), set.line(&*name, Theme::text(Face::Text, TEXT_META, ink), 120.0));
        let tab = Rect::from_min_size(left, vec2(word.size().x + 40.0, phone::BUTTON));
        if on {
            ui.painter().rect_filled(tab, RADIUS_MD, theme.active);
        }
        let pressed = press(ui, Id::unique(("side", nth)), tab, &name, Look::Bare, theme);
        ui.ctx().accesskit_node_builder(pressed.id, |node| {
            node.set_role(Role::Tab);
            node.set_selected(on);
        });
        ui.painter().galley(tab.left_center() + vec2(10.0, -mark.size().y / 2.0), mark, ink);
        ui.painter().galley(tab.left_center() + vec2(30.0, -word.size().y / 2.0), word, ink);
        if pressed.clicked() && !on {
            orders.push(Order::Panel(Wish::Show(surface)));
        }
        left.x = tab.right() + 2.0;
    }
    ui.painter().hline(place.x_range(), place.top() + phone::HEAD - 0.5, Theme::hairline(theme.border));
    phone::HEAD
}

impl Layout {
    /// What takes the keyboard in the panel: the tab in front, else the first of what it can open.
    pub fn landing(&self, thread: ThreadId, words: &Words, store: &Store) -> Id {
        let tabs = self.tabs(thread).filter(|tabs| tabs.front().is_some());
        let first = || Surface::shown(store).next().map(|one| Id::unique("tile").with(one.card(words).1));
        tabs.map(|tabs| tab_id(tabs.at)).or_else(first).unwrap_or(Id::unique("launcher"))
    }
}

impl Panel {
    /// Gives the panel its side of the page. A conversation without one has all of it.
    pub fn place(&mut self, ctx: &Context, layout: &mut Layout, thread: Option<ThreadId>, page: Rect) -> Place {
        if thread != self.thread {
            *self = Self {
                thread,
                float: std::mem::take(&mut self.float),
                hold: self.hold,
                room: self.room,
                ..Self::default()
            };
        }
        let id = Id::unique("panel").with(thread);
        let open = thread.is_some_and(|thread| layout.is_open(thread));
        let share = glide(ctx, id.with("open"), f32::from(u8::from(open)));
        if share == 0.0 {
            (self.asked, self.grown, self.over, self.room) = (None, false, false, None);
            self.panes.clear();
            return Place { page, laid: page, panel: None, over: false, floats: None };
        }
        let grown = glide(ctx, id.with("grown"), f32::from(u8::from(self.grown)));
        if self.float.on {
            (self.over, self.room) = (false, None);
            let (left, all) = self.float.place(page);
            let wide = if self.grown { all.width() } else { left.width() };
            let panel = Some((left.lerp_towards(&all, grown), wide));
            return Place { page, laid: page, panel, over: true, floats: Some(if open { 1.0 } else { share }) };
        }
        let window = ctx.content_rect().width();
        let over = window <= NARROW || page.width() < LEAST + FRAME_GAP + BESIDE;
        self.over = over;
        let is_phone = phone::is_on(ctx);
        let most = if over { page.width() } else { widest(page.width(), window) };
        if !over {
            layout.weigh(page.width());
        }
        self.resized(layout.wide, (!over && !self.grown).then_some(most));
        // Over the page it takes nothing from it: more of the window is its own.
        let least = if over { (window * 0.42).clamp(LEAST, 448.0) } else { LEAST };
        let wide = thread
            .map_or(layout.wide, |thread| layout.wide(thread))
            .min(self.hold.filter(|_| !over).unwrap_or(f32::INFINITY));
        let wide = if is_phone { most } else { wide.max(least).min(most) };
        let left = |wide: f32| lerp(page.right() + FRAME_GAP..=page.right() - wide, share);
        let width = lerp(wide..=page.width(), grown);
        let ground = Rect::from_min_size(pos2(left(width), page.top()), vec2(width, page.height()));
        let card = if over { page } else { page.with_max_x(left(wide) - FRAME_GAP) };
        let last = if open && !over { page.width() - wide - FRAME_GAP } else { page.width() };
        let still = share == 1.0 || over;
        let laid = if still { card } else { Rect::from_center_size(card.center(), vec2(last, page.height())) };
        let wide = if self.grown { page.width() } else { wide };
        Place { page: card, laid, panel: Some((ground, wide)), over, floats: None }
    }

    /// The window or the list changed. With more room it keeps the width it showed and the conversation takes the rest;
    /// with less it gets narrower, and stays so when the room comes back.
    fn resized(&mut self, wide: f32, most: Option<f32>) {
        let (Some(was), Some(most)) = (std::mem::replace(&mut self.room, most), most) else { return };
        if was == most {
            return;
        }
        let shown = wide.min(was).min(self.hold.unwrap_or(f32::INFINITY));
        let now = wide.min(most);
        if now > shown {
            self.hold = Some(shown);
        } else if self.hold.is_some() {
            self.hold = Some(now);
        }
        self.hold.take_if(|hold| *hold >= wide);
    }

    /// Draws it, once the page is.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        link: &Link,
        layout: &mut Layout,
        place: &Place,
        orders: &mut Vec<Order>,
    ) {
        let (Some((ground, wide)), Some(thread)) = (place.panel, self.thread) else {
            return;
        };
        if place.over && scrim(ui, view, place, ground) {
            orders.push(Order::Panel(Wish::Toggle));
        }
        let mut inside = |ui: &mut Ui| {
            let theme = view.set.theme;
            ui.set_opacity(place.floats.unwrap_or(1.0));
            // On a phone it is a page of its own, under the head of the conversation.
            let is_phone = phone::is_on(ui.ctx());
            let round = if is_phone { 0 } else { RADIUS_LG };
            if place.over && !is_phone {
                ui.painter().add(theme.shadow().as_shape(ground, RADIUS_LG));
            }
            // One that is over a conversation hides it.
            let shape = if is_phone {
                Shape::rect_filled(ground, 0, theme.card)
            } else if place.over || place.floats.is_some() {
                theme.cover(ui.ctx(), Ground::Page, ground, round)
            } else {
                theme.ground(ui.ctx(), Ground::Page, ground, round)
            };
            ui.painter().add(shape);
            if !is_phone {
                ui.painter().rect_stroke(ground, RADIUS_LG, Theme::hairline(theme.frame_edge), StrokeKind::Inside);
            }
            let called = std::mem::take(&mut self.called);
            let title = ground.with_max_y(ground.top() + STRIP);
            let moves = place.floats.is_some() && !self.grown;
            if moves {
                self.float.title(ui, view, ground, title);
            } else if !self.grown && !is_phone && handle(ui, view, ground, (layout, thread), place) {
                self.hold = None;
            }
            let aim = layout.aim(thread);
            let none = Tabs::default();
            let tabs = layout.tabs(thread).unwrap_or(&none);
            let mut still = Rect::from_min_size(ground.min, vec2(wide, ground.height()));
            let front = tabs.front();
            if let Some(front) = front.filter(|_| is_phone && view.mochi().is_some()) {
                still.min.y += sides(ui, view, still, front, orders);
            }
            match front {
                Some(front) => self.enter(view, link, (thread, front, aim, layout)),
                None => self.leave(),
            }
            let has_head = front.and_then(|front| self.pane(front)).is_some_and(|pane| pane.has_head(view));
            let strip = Strip::new(view, ui.ctx(), still, tabs, has_head);
            let more = self.strip(ui, view, &strip, tabs, orders);
            let body = Rect::from_min_max(pos2(ground.left() + 1.0, strip.all.bottom()), still.max - vec2(1.0, 1.0));
            let salt = front.map(|front| front.card(view.set.words).1);
            if let Some((head, pane)) = strip.head.zip(front.and_then(|front| self.pane(front))) {
                ui.scope_builder(UiBuilder::new().max_rect(head).id_salt(("head", &salt)), |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(head.expand(2.0)).intersect(ground));
                    pane.head(ui, view, head, orders);
                });
            }
            let own = lit::Page { id: Id::unique(("panel", &salt)), shown: body.intersect(ground), item: None };
            let (ctx, layer) = (ui.ctx().clone(), ui.layer_id());
            let (since, side) = self.turns(&ctx, view, front);
            arrive((&ctx, layer), Arrival::page(side), since, || {
                ui.scope_builder(UiBuilder::new().max_rect(body).id_salt(salt), |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(body).intersect(ground));
                    match front.and_then(|front| self.pane(front)) {
                        Some(pane) => lit::page(&ctx, own, || pane.show(ui, view, orders)),
                        None => launcher(ui, view, (called, more, &mut self.switcher), orders),
                    }
                });
            });
            if moves {
                self.float.edges(ui, view, ground, view.set.words.say(RESIZE_PANEL));
            }
        };
        if !place.over {
            return inside(ui);
        }
        let area = over("panel over");
        // A press beside it does not put what is behind over it. A sheet of a phone is over both.
        if !(phone::is_on(ui.ctx()) && egui::Popup::is_any_open(ui.ctx())) {
            ui.ctx().move_to_top(area.layer());
        }
        area.fixed_pos(ground.min).show(ui.ctx(), |ui| {
            ui.set_min_size(ground.size());
            inside(ui);
        });
    }

    /// Since when its page is the one in front, and from which side it comes: that of its place among those the launcher
    /// offers. One that comes with the panel itself, or as the panel goes to another conversation, is there at once.
    fn turns(&mut self, ctx: &Context, view: &View, front: Option<&Surface>) -> (f64, f32) {
        let (now, pass) = (ctx.input(|input| input.time), ctx.cumulative_pass_nr());
        let was = self.turned.take().filter(|was| was.pass + 1 >= pass && was.thread == self.thread);
        let turned = match was {
            Some(was) if was.front.as_ref() == front => Turned { pass, ..was },
            was => {
                let place = |of: &Surface| Surface::shown(view.store).position(|one| one == of);
                // The page of a browser is a window of its own, which does not move with what is drawn.
                let moves = |of: &&Surface| !matches!(of, Surface::Browser | Surface::Site(_));
                let places = |of: Option<&Surface>| of.filter(moves).and_then(place);
                let side = match (was.as_ref().and_then(|was| places(was.front.as_ref())), places(front)) {
                    (Some(from), Some(to)) if from != to => SIDE.copysign(to as f32 - from as f32),
                    _ => 0.0,
                };
                let since = if was.is_some() { now } else { f64::NEG_INFINITY };
                Turned { front: front.cloned(), thread: self.thread, since, side, pass }
            }
        };
        let turns = (turned.since, turned.side);
        self.turned = Some(turned);
        turns
    }

    fn pane(&mut self, of: &Surface) -> Option<&mut dyn Pane> {
        self.panes.iter_mut().find(|(surface, _)| surface == of).map(|(_, pane)| &mut **pane)
    }

    /// Has the surface in front there, which asks for what it shows once it comes in view.
    fn enter(
        &mut self,
        view: &View,
        link: &Link,
        (thread, of, aim, layout): (ThreadId, &Surface, Option<String>, &Layout),
    ) {
        let comes = self.asked.as_ref() != Some(of) && !self.rests;
        if comes {
            self.leave();
        }
        if !self.panes.iter().any(|(surface, _)| surface == of) {
            self.panes.push((of.clone(), of.pane()));
        }
        let Some((_, pane)) = self.panes.iter_mut().find(|(surface, _)| surface == of) else {
            return;
        };
        let asks = Asks { link, store: view.store, thread, of };
        if comes {
            self.asked = Some(of.clone());
            pane.ask(&asks);
        }
        if let Some(aim) = aim {
            pane.aim(&aim, &asks);
        }
        pane.heed(layout);
    }
}

/// The most of a page this wide that it takes, in a window this wide.
fn widest(page: f32, window: f32) -> f32 {
    (page - FRAME_GAP - BESIDE).min((window * 0.7).round()).max(LEAST)
}

/// The edge that makes the panel wider, by the pointer or by the arrows. Says whether it did.
fn handle(ui: &Ui, view: &View, ground: Rect, (layout, thread): (&mut Layout, ThreadId), place: &Place) -> bool {
    let grip =
        Rect::from_center_size(ground.left_center() - vec2(FRAME_GAP / 2.0, 0.0), vec2(FRAME_GAP, ground.height()));
    let name = view.set.words.say(RESIZE_PANEL);
    let Pull { by, back } = pull(ui, view.set.theme, Id::unique("panel edge"), grip, name);
    // The desk of a mochi alone gets no wider: the width that is kept is for the others.
    let is_held = by > 0.0 && layout.wide(thread) < layout.wide;
    if back {
        layout.turn();
        return true;
    }
    if by != 0.0 && !is_held {
        // From what is seen, which a small window makes narrower than what was asked.
        let page = ground.width() + FRAME_GAP + place.page.width();
        let most = if place.over { place.page.width() } else { widest(page, ui.ctx().content_rect().width()) };
        layout.pulled((ground.width() + by).min(most));
        return true;
    }
    false
}

/// The surfaces there are, each a tile with the letter that opens it.
fn launcher(ui: &mut Ui, view: &View, (called, more, switcher): (bool, Id, &mut Switcher), orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let id = Id::unique("launcher");
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let from = ui.max_rect().min + vec2(16.0, 16.0);
        let title = set.line(set.words.say(LAUNCHER), Theme::text(Face::Title, TEXT_META, theme.muted), f32::INFINITY);
        let held = ui.interact(Rect::from_min_size(from, title.size()), id, Sense::focusable_noninteractive());
        held.widget_info(|| egui::WidgetInfo::labeled(Role::Label, true, set.words.say(LAUNCHER)));
        if called {
            held.request_focus();
        }
        ui.painter().galley(from, title, theme.muted);
        let is_phone = phone::is_on(ui.ctx());
        // Those of a phone share all of its width.
        let size = if is_phone { vec2((ui.available_width() - 48.0) / 3.0, TILE.y) } else { TILE };
        let across = ((ui.available_width() - 23.0) / (size.x + 8.0)).floor().max(1.0) as usize;
        let top = from.y + 32.3;
        let place = |nth: usize| {
            let at = vec2((nth % across) as f32 * (size.x + 8.0), (nth / across) as f32 * (size.y + 8.0));
            Rect::from_min_size(pos2(from.x, top) + at, size)
        };
        let mut count = 0;
        for (nth, surface) in Surface::shown(view.store).enumerate() {
            let (pressed, taken) = tile(ui, view, place(nth), surface.card(set.words), None);
            if taken {
                orders.push(Order::Panel(Wish::Show(surface.clone())));
            }
            switcher.beside(ui, &pressed, (view, more), surface, orders);
            count = nth + 1;
        }
        if count == 0 {
            let place = Rect::from_min_size(pos2(from.x - 12.0, top), vec2(ui.available_width() - 8.0, TILE.y));
            ui.scope_builder(UiBuilder::new().max_rect(place), |ui| switcher.none(ui, view, more));
            count = across;
        }
        if view.store.shows(Control::Terminal) {
            let shell = (icon::TERMINAL, "Terminal".to_string(), None);
            let (pressed, taken) = tile(ui, view, place(count), shell, None);
            if taken {
                orders.push(Order::Terminal(terminal::Wish::Toggle));
            }
            menu::put_away(ui, view, &pressed, Control::Terminal, orders);
            count += 1;
        }
        let mut end = top + count.div_ceil(across) as f32 * (TILE.y + 8.0);
        if !view.store.apps.is_empty() {
            let name = set.words.say(HEADING);
            let head = set.line(name, Theme::text(Face::Title, TEXT_META, theme.muted), f32::INFINITY);
            let read = Rect::from_min_size(pos2(from.x, end + 8.0), head.size());
            let read = ui.interact(read, id.with("apps"), Sense::hover());
            read.widget_info(|| egui::WidgetInfo::labeled(Role::Heading, true, name));
            ui.painter().galley(pos2(from.x, end + 8.0), head, theme.muted);
            end += 34.0;
        }
        for (nth, app) in view.store.apps.iter().enumerate() {
            let place = place(nth).translate(vec2(0.0, end - top));
            let card = (icon::BLOCKS, app.name.clone(), None);
            if tile(ui, view, place, card, Some(&app.mission)).1 {
                orders.extend(view.shown.thread().map(|thread| opens(thread, app.id)));
            }
            if app.pinned {
                let pin = set.icon(icon::PIN, 13.0, theme.muted);
                let at = Rect::from_min_size(pos2(place.right() - 24.0, place.top() + 6.0), vec2(18.0, 18.0));
                ui.painter().galley(at.center() - pin.size() / 2.0, pin, theme.muted);
                let held = ui.interact(at, Id::unique("tile pinned").with(app.id), Sense::hover());
                held.widget_info(|| egui::WidgetInfo::labeled(Role::Label, true, set.words.say(PINNED)));
                held.on_hover_text(set.words.say(PINNED));
            }
        }
        end += view.store.apps.len().div_ceil(across) as f32 * (TILE.y + 8.0);
        ui.set_height(end - ui.max_rect().top());
    });
}

/// `about` says more of it than its name does.
fn tile(
    ui: &Ui,
    view: &View,
    place: Rect,
    (mark, name, key): (char, String, Option<Key>),
    about: Option<&str>,
) -> (Response, bool) {
    let (set, theme) = (view.set, view.set.theme);
    // A phone has no keys to press.
    let key = key.filter(|_| !phone::is_on(ui.ctx()));
    let letter = key.map(Key::name);
    let pressed = press(
        ui,
        about.map_or(Id::unique("tile"), |about| Id::unique(("app", about))).with(&name),
        place,
        &name,
        Look::Outline,
        theme,
    );
    let ink = crate::sheet::ink(ui, &pressed, theme);
    let icon = set.icon(mark, 22.0, ink);
    // A long name takes two lines, and the sign goes up for them.
    let mut job = LayoutJob::single_section(name.clone(), Theme::text(Face::Title, TEXT_META, theme.foreground));
    job.wrap = TextWrapping { max_width: place.width() - 16.0, max_rows: 2, ..TextWrapping::default() };
    job.halign = Align::Center;
    let label = set.job(job);
    let (middle, tall) = (place.center().x, 34.0 + label.size().y);
    let top = place.center().y + 2.0 - tall / 2.0;
    ui.painter().galley(pos2(middle, top + 11.0) - icon.size() / 2.0, icon, ink);
    ui.painter().galley(pos2(middle, top + 34.0), label, ink);
    if let Some(letter) = letter {
        let ink = theme.foreground.gamma_multiply(if pressed.hovered() || pressed.has_focus() { 1.0 } else { 0.6 });
        let sign = set.line(letter, Theme::text(Face::Text, TEXT_META, ink), 20.0);
        let size = vec2(sign.size().x + 12.0, 21.0);
        let key = Rect::from_min_size(pos2(place.right() - 7.0 - size.x, place.top() + 7.0), size);
        ui.painter().rect_stroke(key, 6, Theme::hairline(theme.edge), StrokeKind::Inside);
        ui.painter().galley(key.center() - sign.size() / 2.0, sign, ink);
    }
    // A letter that is written somewhere is not for the tiles.
    let typed = !ui.ctx().text_edit_focused()
        && key.is_some_and(|key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)));
    let pressed = pressed.on_hover_text(about.map_or_else(|| set.words.open_card(&name, letter), Into::into));
    let taken = pressed.clicked() || typed;
    (pressed, taken)
}

fn over(name: &str) -> Area {
    Area::new(Id::unique(name)).order(egui::Order::Middle).constrain(false).fade_in(false)
}

/// Darkens what a panel leaves of the page it is over. Says whether it was pressed there, which puts the panel away.
fn scrim(ui: &Ui, view: &View, place: &Place, ground: Rect) -> bool {
    if place.floats.is_some() || ground.width() >= place.page.width() {
        return false;
    }
    let screen = ui.ctx().content_rect();
    let under = Rect::from_x_y_ranges(screen.x_range(), place.page.top()..=ground.bottom() + FRAME_GAP);
    let share = (place.page.right() + FRAME_GAP - ground.left()) / (ground.width() + FRAME_GAP);
    let shown = over("panel scrim").fixed_pos(under.min).show(ui.ctx(), |ui| {
        ui.painter().rect_filled(under, 0, view.set.theme.scrim().gamma_multiply(share.min(1.0)));
        ui.allocate_rect(under, Sense::click() - Sense::FOCUSABLE).clicked()
    });
    shown.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conversation_has_what_the_window_gains() {
        let mut panel = Panel::default();
        let mut shown = |most: f32| {
            panel.resized(800.0, Some(most));
            800.0_f32.min(most).min(panel.hold.unwrap_or(f32::INFINITY))
        };
        assert_eq!([500.0, 900.0, 400.0, 900.0].map(&mut shown), [500.0, 500.0, 400.0, 400.0]);
    }

    #[test]
    fn a_wide_window_leaves_a_share_of_itself() {
        assert_eq!(widest(2372.0, 2388.0), 1672.0);
        assert_eq!(widest(1000.0, 1280.0), 540.0);
        assert_eq!(widest(700.0, 1000.0), LEAST);
    }
}
