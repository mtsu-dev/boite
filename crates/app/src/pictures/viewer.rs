//! A picture over all of the window, with the others of the conversation before and after it: it comes nearer under the
//! pointer, moves once it is larger than its place, and can be copied or kept.

mod tools;

use super::{
    Held, Picture, bytes,
    kept::Stored,
    picture_name, printed,
    shapes::{self, Near},
    taken,
    view::View,
};
use crate::{
    app::Order,
    desk::bar,
    link::Link,
    markdown::chart,
    motion::takes,
    sheet::{IS_COPIED, Setter, Sheet},
    shown::{
        self, Want, Which,
        film::{self, Told},
    },
    store::{Conversation, News, Store},
    theme::{RADIUS_MD, Theme},
    words::Words,
    zoom,
};
use api::{
    MessageId,
    composer::{Asset, AssetGet},
    messages::{Artifact, File, Image, Outline, Part},
};
use egui::{
    Color32, Context, CornerRadius, CursorIcon, Event, EventFilter, Id, Key, Modal, Modifiers, PointerButton, Pos2,
    Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo, epaint::RectShape, pos2, vec2,
};
use std::sync::Arc;

/// From the edge of the window to what stands at it.
const EDGE: f32 = 16.0;
/// Android takes a picture from an application that serves it, which this one does not.
const COPIES: bool = !cfg!(target_os = "android");
/// The height of a group of tools.
const TALL: f32 = 42.0;
/// A step of the buttons and of the keys.
const STEP: f32 = 0.5;
/// How much of the window the ground hides: what is behind is not to be read.
const SHADE: f32 = 0.88;
/// How long a step takes to settle, in seconds.
const SETTLE: f32 = 0.16;
/// How far a finger pulls a picture to put it away or to see the next, or an eighth of the window where that is more.
const PULL: f32 = 56.0;
/// How long it says that something is done.
const TOLD: f64 = 1.8;

/// Where a person has a picture go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Clipboard,
    Downloads,
    /// To another program, which they choose.
    Others,
}

/// What is looked at.
#[derive(Clone, Debug)]
pub enum Seen {
    Picture(Picture),
    /// One of a box, that was not sent yet.
    Stored(Stored),
    /// A diagram, by its source: it is drawn again at each size.
    Chart(String),
    /// It plays there as it does where it stands.
    Film(Arc<Told>),
}

impl Seen {
    /// Where a picture stands.
    fn held(&self, ctx: &Context) -> Option<Held> {
        match self {
            Self::Picture(picture) => picture.held(ctx),
            Self::Stored(kept) => kept.held(ctx),
            Self::Chart(_) | Self::Film(_) => None,
        }
    }

    /// What asks for it.
    fn fetch(&self) -> Option<Order> {
        match self {
            Self::Picture(picture) => Some(Order::Fetch(*picture)),
            Self::Stored(kept) => Some(Order::FetchKept(kept.clone())),
            Self::Chart(_) | Self::Film(_) => None,
        }
    }

    /// Gives it there.
    pub fn take(
        self,
        (ctx, words): (&Context, &'static Words),
        link: &Link,
        store: &Store,
        (name, to): (String, To),
    ) -> Option<()> {
        match self {
            Self::Picture(picture) => picture.take(link, store.open.as_ref()?, name, to),
            Self::Stored(kept) => link.try_ask::<AssetGet>(Asset { asset_id: kept.asset }, move |answer| {
                let problem = answer.as_ref().err().map(|problem| problem.message.clone());
                let came = answer.ok().and_then(|file| bytes(&file.data));
                News::Taken(taken(came, problem, &name, to))
            }),
            Self::Chart(source) => {
                let set = Setter { ctx, theme: &Theme::of(ctx), words };
                printed::take(&set, link, &source, name, to)?;
            }
            // It is had as any file is.
            Self::Film(_) => return None,
        }
        Some(())
    }
}

pub struct Viewer {
    items: Vec<(Seen, String)>,
    at: usize,
    view: View,
    /// It goes to its new place by itself, and does not follow a hand.
    settles: bool,
    /// How far a finger holds it from its place, down or to a side.
    pull: Vec2,
    /// Two fingers were on it, and one still is.
    pinched: bool,
    /// The diagram as large as it is made, and as it was last drawn.
    chart: Option<(Vec2, f32, Sheet)>,
    /// What is drawn again of a picture of shapes.
    near: Option<Near>,
    /// What there is to say, and until when when it goes by itself.
    told: Option<(String, f64)>,
    /// What had the keyboard before.
    before: Option<Id>,
    begun: bool,
}

impl Viewer {
    /// Opens on a picture, among those of the conversation when it is one of them.
    pub fn new(open: Option<&Conversation>, picture: Picture, name: String) -> Self {
        let mut items: Vec<_> = open.map(gallery).unwrap_or_default();
        let same = |(seen, _): &(Seen, String)| matches!(seen, Seen::Picture(one) if *one == picture.whole());
        let at = items.iter().position(same).unwrap_or_else(|| {
            items = vec![(Seen::Picture(picture.whole()), name)];
            0
        });
        Self::of(items, at)
    }

    /// Opens on a film, among them too.
    pub fn film(open: Option<&Conversation>, film: Arc<Told>) -> Self {
        let mut items: Vec<_> = open.map(gallery).unwrap_or_default();
        let same = |(seen, _): &(Seen, String)| matches!(seen, Seen::Film(one) if one.of == film.of);
        let at = items.iter().position(same).unwrap_or_else(|| {
            items = vec![(Seen::Film(film.clone()), film.name.clone())];
            0
        });
        Self::of(items, at)
    }

    /// Opens on one of those of a box, each with the name of its bytes and its own.
    pub fn kept(all: Vec<(String, String)>, at: usize) -> Self {
        let seen = |(asset, name)| (Seen::Stored(Stored { asset, whole: true }), name);
        Self::of(all.into_iter().map(seen).collect(), at)
    }

    /// Opens on a diagram.
    pub fn chart(source: String, words: &Words) -> Self {
        Self::of(vec![(Seen::Chart(source), words.say(chart::DIAGRAM).into())], 0)
    }

    const fn of(items: Vec<(Seen, String)>, at: usize) -> Self {
        Self {
            items,
            at,
            view: View::FITTED,
            settles: false,
            pull: Vec2::ZERO,
            pinched: false,
            chart: None,
            near: None,
            told: None,
            before: None,
            begun: false,
        }
    }

    /// What became of a copy or of a file: why not, or that it is there.
    pub fn tell(&mut self, ctx: &Context, words: &Words, done: Result<bool, String>) {
        let until = ctx.input(|input| input.time) + TOLD;
        self.told = Some(match done {
            Ok(copied) => (words.say(if copied { IS_COPIED } else { shown::SAVED }).into(), until),
            Err(why) => (why, f64::INFINITY),
        });
    }

    /// Draws it. Returns whether it stays open.
    pub fn show(&mut self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) -> bool {
        let window = ui.ctx().content_rect();
        if !std::mem::replace(&mut self.begun, true) {
            self.before = ui.memory(|memory| memory.focused());
        }
        let modal = Modal::new(Id::unique("picture"))
            .frame(egui::Frame::NONE)
            .backdrop_color(set.theme.frame.gamma_multiply(SHADE));
        let shown = modal.show(ui.ctx(), |ui| {
            ui.allocate_exact_size(window.size(), Sense::hover());
            self.lay(ui, set, bar::below(ui.ctx()), orders)
        });
        let stays = !shown.inner && !shown.should_close();
        if !stays && let Some(before) = self.before {
            ui.memory_mut(|memory| memory.request_focus(before));
        }
        if !stays && let Some(film) = self.plays() {
            film::uncovered(ui.ctx(), film.of);
        }
        stays
    }

    /// The film that is looked at.
    fn plays(&self) -> Option<Arc<Told>> {
        if let Seen::Film(film) = &self.items[self.at].0 { Some(film.clone()) } else { None }
    }

    /// All of it. Returns whether it is to be closed.
    fn lay(&mut self, ui: &mut Ui, set: &Setter, window: Rect, orders: &mut Vec<Order>) -> bool {
        let stage = window.shrink2(vec2(0.0, EDGE + TALL));
        let fitted = self.fitted(ui, set, stage.size(), orders);
        let menu = egui::Popup::is_any_open(ui.ctx());
        if !menu {
            self.keys(ui, orders);
        }
        let mut closes = self.stage(ui, set, stage, (fitted, menu), orders);
        self.view = self.view.bounded(fitted.unwrap_or_default().1, stage.size());
        self.caption(ui, set, window, fitted.map(|(made, _)| made));
        closes |= self.tools(ui, set, window, orders);
        self.nearer(ui, set, window);
        self.others(ui, set, window);
        self.notice(ui, set, window, fitted.is_none());
        // The arrows go from one to the next, and not from button to button.
        if let Some(focused) = ui.memory(|memory| memory.focused()) {
            let filter = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(focused, filter));
        }
        closes
    }

    /// The size it was made in, and the one that fits: a picture is never drawn larger than it is. A diagram is, and
    /// so are shapes.
    fn fitted(&mut self, ui: &Ui, set: &Setter, stage: Vec2, orders: &mut Vec<Order>) -> Option<(Vec2, Vec2)> {
        let room = stage - Vec2::splat(EDGE * 2.0);
        match &self.items[self.at].0 {
            Seen::Chart(source) => {
                if self.chart.is_none() {
                    self.chart = chart::sized(set, source, 1.0).ok().map(|sheet| (sheet.size, 1.0, sheet));
                }
                let (made, ..) = self.chart.as_ref()?;
                Some((*made, *made * (room / *made).min_elem().max(0.0)))
            }
            Seen::Film(film) => {
                // Until it is open it has the place of most of them.
                let made = film::size(ui.ctx(), film.of).unwrap_or(vec2(1280.0, 720.0));
                Some((made, made * (room / made).min_elem().clamp(0.0, 1.0)))
            }
            seen => match seen.held(ui.ctx()) {
                None => {
                    orders.extend(seen.fetch());
                    None
                }
                Some(Held::There(_, made, shapes)) => {
                    let most = if shapes.is_some() { f32::INFINITY } else { 1.0 };
                    Some((made, made * (room / made).min_elem().clamp(0.0, most)))
                }
                Some(_) => None,
            },
        }
    }

    fn keys(&mut self, ui: &Ui, orders: &mut Vec<Order>) {
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        if let Some(film) = self.plays() {
            // The arrows go through a film that is alone, and from one thing to the next otherwise.
            let alone = if self.items.len() == 1 { 5.0 } else { 0.0 };
            for (key, does) in [
                (Key::Space, film::Key::Turn),
                (Key::K, film::Key::Turn),
                (Key::M, film::Key::Quiet),
                (Key::J, film::Key::By(-10.0)),
                (Key::L, film::Key::By(10.0)),
                (Key::ArrowLeft, film::Key::By(-alone)),
                (Key::ArrowRight, film::Key::By(alone)),
            ] {
                if !(matches!(does, film::Key::By(by) if by == 0.0)) && pressed(Modifiers::NONE, key) {
                    film::key(ui.ctx(), film.of, &does, orders);
                }
            }
        }
        if pressed(Modifiers::NONE, Key::ArrowLeft) {
            self.go(ui.ctx(), self.at.wrapping_sub(1));
        }
        if pressed(Modifiers::NONE, Key::ArrowRight) {
            self.go(ui.ctx(), self.at + 1);
        }
        if pressed(Modifiers::NONE, Key::Plus) || pressed(Modifiers::NONE, Key::Equals) {
            self.step(STEP);
        }
        if pressed(Modifiers::NONE, Key::Minus) {
            self.step(-STEP);
        }
        if pressed(Modifiers::NONE, Key::Num0) {
            (self.view, self.settles) = (View::FITTED, true);
        }
        let copies = ui.input_mut(|input| {
            let before = input.events.len();
            input.events.retain(|event| !matches!(event, Event::Copy));
            input.events.len() < before
        });
        if copies && COPIES {
            self.take(To::Clipboard, orders);
        }
    }

    /// Hears the key that saves, which the window has another use for elsewhere.
    pub fn saves(&mut self, ui: &Ui, orders: &mut Vec<Order>) {
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::S)) {
            self.take(To::Downloads, orders);
        }
    }

    fn go(&mut self, ctx: &Context, to: usize) {
        if to < self.items.len() && to != self.at {
            self.plays().into_iter().for_each(|film| film::pause(ctx, film.of));
            (self.at, self.view, self.settles) = (to, View::FITTED, false);
            (self.chart, self.told) = (None, None);
        }
    }

    fn step(&mut self, by: f32) {
        // A film is whole in its place: its tools are at its foot.
        if self.plays().is_some() {
            return;
        }
        (self.view, self.settles) = (self.view.around(self.view.scale + by, Vec2::ZERO), true);
    }

    fn take(&mut self, to: To, orders: &mut Vec<Order>) {
        let (seen, name) = &self.items[self.at];
        if let Seen::Film(film) = seen {
            let want = match to {
                To::Clipboard => return,
                To::Downloads => Want::Save,
                To::Others => Want::Send,
            };
            return orders.push(Order::File(film.of, want));
        }
        orders.push(Order::Take(seen.clone(), name.clone(), to));
        self.told = None;
    }

    /// The picture, and what the pointer does with it. Returns whether what is around it was pressed.
    fn stage(
        &mut self,
        ui: &Ui,
        set: &Setter,
        stage: Rect,
        (fitted, menu): (Option<(Vec2, Vec2)>, bool),
        orders: &mut Vec<Order>,
    ) -> bool {
        let name = &self.items[self.at].1;
        // It takes no keyboard: its keys are heard wherever that is.
        let held = ui.interact(stage, ui.scope_id().with("stage"), Sense::click_and_drag() - Sense::FOCUSABLE);
        held.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
        // What a reader of the screen presses is the picture, and has no place.
        let is_pressed = held.clicked_by(PointerButton::Primary);
        let Some((_, fitted)) = fitted else {
            return is_pressed;
        };
        let from = |at: Pos2| at - stage.center();
        let is_film = self.plays().is_some();
        let fingers = ui.input(|input| input.multi_touch());
        let is_pinched = fingers.is_some();
        let two = fingers.filter(|_| !menu && !is_film);
        if let Some(two) = two {
            let scale = self.view.scale * two.zoom_delta;
            (self.view, self.settles) = (self.view.around(scale, from(two.center_pos)), false);
            self.view.by += two.translation_delta;
        } else if let Some(at) = held.hover_pos().filter(|_| !menu && !is_film) {
            zoom::Own::Wheel.keep(ui.ctx());
            let (by, pinch) = ui.input(|input| (input.smooth_scroll_delta(), input.zoom_delta()));
            if pinch != 1.0 || by.y != 0.0 && by.y.abs() >= by.x.abs() {
                let scale = self.view.scale * pinch * if pinch == 1.0 { (by.y / NOTCH).exp() } else { 1.0 };
                (self.view, self.settles) = (self.view.around(scale, from(at)), false);
            } else if by.x != 0.0 {
                self.view.by.x += by.x;
                self.settles = false;
            }
        }
        if self.pulled(ui, &held, is_pinched, stage.size()) {
            return true;
        }
        if held.dragged() && self.view.scale > 1.0 && two.is_none() {
            self.view.by += held.drag_delta();
            self.settles = false;
        }
        self.view = self.view.bounded(fitted, stage.size());
        let shown = self.settled(ui);
        let place = Rect::from_center_size(stage.center() + shown.by + self.pull, fitted * shown.scale);
        if let Some(film) = self.plays() {
            film::large(ui, set, place, &film, orders);
        } else {
            self.paint(ui, set, stage, place);
        }
        let on = held.interact_pointer_pos().or_else(|| held.hover_pos()).filter(|at| place.contains(*at));
        if held.hovered() {
            ui.set_cursor_icon(match on {
                None => CursorIcon::ZoomOut,
                Some(_) if self.view.scale <= 1.0 => CursorIcon::Default,
                Some(_) if held.dragged() => CursorIcon::Grabbing,
                Some(_) => CursorIcon::Grab,
            });
        }
        if let Some(at) = on.filter(|_| held.double_clicked() && !is_film) {
            (self.view, self.settles) = (self.view.turned(from(at)).bounded(fitted, stage.size()), true);
        }
        is_pressed && on.is_none() && !menu
    }

    /// A finger that pulls a whole picture: down or up puts it away, to a side brings the one beside it. Says whether it
    /// is put away.
    fn pulled(&mut self, ui: &Ui, held: &Response, two: bool, room: Vec2) -> bool {
        let touched = ui.input(egui::InputState::any_touches);
        self.pinched = touched && (two || self.pinched);
        if held.dragged() && touched {
            let from = held.total_drag_delta().filter(|_| !self.pinched && self.view.scale <= 1.0).unwrap_or_default();
            self.pull = if from.x.abs() > from.y.abs() { vec2(from.x, 0.0) } else { vec2(0.0, from.y) };
            return false;
        }
        let pull = std::mem::take(&mut self.pull);
        if pull.x.abs() > PULL.max(room.x / 8.0) {
            self.go(ui.ctx(), if pull.x > 0.0 { self.at.wrapping_sub(1) } else { self.at + 1 });
        }
        pull.y.abs() > PULL.max(room.y / 8.0)
    }

    /// Where it is on its way to where it goes.
    fn settled(&self, ui: &Ui) -> View {
        let time = if self.settles { takes(ui.ctx(), SETTLE) } else { 0.0 };
        let id = ui.scope_id().with(("view", self.at));
        let to = |name, value| ui.ctx().animate_value_with_time(id.with(name), value, time);
        let View { scale, by } = self.view;
        View { scale: to("scale", scale), by: vec2(to("x", by.x), to("y", by.y)) }
    }

    fn paint(&mut self, ui: &Ui, set: &Setter, stage: Rect, place: Rect) {
        let painter = ui.painter().with_clip_rect(stage);
        match &self.items[self.at].0 {
            Seen::Chart(source) => {
                painter.rect_filled(place.expand(EDGE), RADIUS_MD, set.theme.code);
                let Some((made, scale, sheet)) = &mut self.chart else {
                    return;
                };
                // Its letters are laid out for each size, in steps that no eye sees.
                let wanted = ((place.width() / made.x * 50.0).round() / 50.0).max(0.02);
                if *scale != wanted
                    && let Ok(drawn) = chart::sized(set, source, wanted)
                {
                    (*scale, *sheet) = (wanted, drawn);
                }
                sheet.paint(&painter, place.center() - sheet.size / 2.0);
            }
            seen => {
                let Some(Held::There(texture, _, shapes)) = seen.held(ui.ctx()) else { return };
                let corners = CornerRadius::same(RADIUS_MD);
                if let Some(shapes) = shapes {
                    let near = self.near.take().filter(|near| near.is_of(&shapes));
                    let near = self.near.insert(near.unwrap_or_else(|| Near::new(shapes)));
                    near.paint(&painter, &texture, place, corners);
                } else {
                    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                    let shape = RectShape::filled(place, corners, Color32::WHITE);
                    painter.add(shape.with_texture(texture.id(), whole));
                }
            }
        }
    }
}

/// So many points of a wheel bring it nearer by the base of the logarithm.
const NOTCH: f32 = 180.0;

fn filmed(of: Which, name: &str, outline: &Outline) -> Seen {
    Seen::Film(Arc::new(Told { of, name: name.into(), bytes: outline.bytes, is_known: true }))
}

/// The pictures and the films of a conversation, in the order they are read.
fn gallery(open: &Conversation) -> Vec<(Seen, String)> {
    let messages = open.messages.iter();
    let parts =
        messages.flat_map(|message| message.parts.iter().enumerate().map(|(at, part)| (message.head.id, at, part)));
    let seen = |(message, part, of): (MessageId, usize, &Part)| {
        if open.shapes.get(&(message, part)) == Some(&None) {
            return None;
        }
        let name = match of {
            Part::Image(Image { outline, .. })
            | Part::File(File { outline, .. })
            | Part::Artifact(Artifact { outline, .. })
                if outline.gone.is_some() =>
            {
                return None;
            }
            Part::Artifact(file) if file.mime_type.starts_with("video/") => {
                return Some((filmed((message, part), &file.name, &file.outline), file.name.clone()));
            }
            Part::File(file) if file.mime_type.starts_with("video/") => {
                let name = file.name.as_ref().unwrap_or(&file.mime_type);
                return Some((filmed((message, part), name, &file.outline), name.clone()));
            }
            Part::Image(image) => image.alt.clone().unwrap_or_else(|| picture_name(None, &image.mime_type)),
            Part::Artifact(file) if shapes::is_seen(&file.mime_type) => file.name.clone(),
            Part::File(file) if shapes::is_seen(&file.mime_type) => {
                file.name.clone().unwrap_or_else(|| picture_name(None, &file.mime_type))
            }
            Part::WindowCapture(taken) if taken.thumbnail.is_some() => taken.process.clone(),
            _ => return None,
        };
        let picture = Picture { message, part, document: None, side: 0 };
        Some((Seen::Picture(picture.whole()), name))
    };
    parts.filter_map(seen).collect()
}
