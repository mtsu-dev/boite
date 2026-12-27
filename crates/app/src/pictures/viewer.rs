//! A picture over all of the window, with the others of the conversation before and after it: it comes nearer under the
//! pointer, moves once it is larger than its place, and can be copied or kept.

mod tools;

use super::{Held, Picture, picture_name, printed, view::View};
use crate::{
    app::Order,
    link::Link,
    markdown::chart,
    sheet::{IS_COPIED, Setter, Sheet},
    shown,
    store::{Conversation, Store},
    theme::{RADIUS_MD, Theme},
    words::Words,
};
use api::{MessageId, attachments::IMAGES, messages::Part};
use egui::{
    Color32, Context, CornerRadius, CursorIcon, Event, EventFilter, Id, Key, Modal, Modifiers, Pos2, Rect, Role, Sense,
    Ui, Vec2, WidgetInfo, epaint::RectShape, pos2, vec2,
};

/// From the edge of the window to what stands at it.
const EDGE: f32 = 16.0;
/// The height of a group of tools.
const TALL: f32 = 42.0;
/// A step of the buttons and of the keys.
const STEP: f32 = 0.5;
/// How much of the window the ground hides: what is behind is not to be read.
const SHADE: f32 = 0.88;
/// How long a step takes to settle, in seconds.
const SETTLE: f32 = 0.16;
/// How long it says that something is done.
const TOLD: f64 = 1.8;

/// What is looked at.
#[derive(Clone, Debug)]
pub enum Seen {
    Picture(Picture),
    /// A diagram, by its source: it is drawn again at each size.
    Chart(String),
}

impl Seen {
    /// Gives it to the clipboard or to the downloads.
    pub fn take(
        self,
        (ctx, words): (&Context, &'static Words),
        link: &Link,
        store: &Store,
        (name, saves): (String, bool),
    ) -> Option<()> {
        match self {
            Self::Picture(picture) => picture.take(link, store.open.as_ref()?, name, saves),
            Self::Chart(source) => {
                let set = Setter { ctx, theme: &Theme::of(ctx), words };
                printed::take(&set, link, &source, name, saves)?;
            }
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
    /// The diagram as large as it is made, and as it was last drawn.
    chart: Option<(Vec2, f32, Sheet)>,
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

    /// Opens on a diagram.
    pub fn chart(source: String, words: &Words) -> Self {
        Self::of(vec![(Seen::Chart(source), words.say(chart::DIAGRAM).into())], 0)
    }

    const fn of(items: Vec<(Seen, String)>, at: usize) -> Self {
        Self { items, at, view: View::FITTED, settles: false, chart: None, told: None, before: None, begun: false }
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
            self.lay(ui, set, window, orders)
        });
        let stays = !shown.inner && !shown.should_close();
        if !stays && let Some(before) = self.before {
            ui.memory_mut(|memory| memory.request_focus(before));
        }
        stays
    }

    /// All of it. Returns whether it is to be closed.
    fn lay(&mut self, ui: &mut Ui, set: &Setter, window: Rect, orders: &mut Vec<Order>) -> bool {
        let stage = window.shrink2(vec2(0.0, EDGE + TALL));
        let fitted = self.fitted(ui, set, stage.size(), orders);
        let menu = egui::Popup::is_any_open(ui.ctx());
        if !menu {
            self.keys(ui, orders);
        }
        let mut closes = self.stage(ui, set, stage, fitted, menu);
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

    /// The size it was made in, and the one that fits: a picture is never drawn larger than it is, a diagram is.
    fn fitted(&mut self, ui: &Ui, set: &Setter, stage: Vec2, orders: &mut Vec<Order>) -> Option<(Vec2, Vec2)> {
        let room = stage - Vec2::splat(EDGE * 2.0);
        match &self.items[self.at].0 {
            Seen::Picture(picture) => match picture.held(ui.ctx()) {
                None => {
                    orders.push(Order::Fetch(*picture));
                    None
                }
                Some(Held::There(_, made)) => Some((made, made * (room / made).min_elem().clamp(0.0, 1.0))),
                Some(_) => None,
            },
            Seen::Chart(source) => {
                if self.chart.is_none() {
                    self.chart = chart::sized(set, source, 1.0).ok().map(|sheet| (sheet.size, 1.0, sheet));
                }
                let (made, ..) = self.chart.as_ref()?;
                Some((*made, *made * (room / *made).min_elem().max(0.0)))
            }
        }
    }

    fn keys(&mut self, ui: &Ui, orders: &mut Vec<Order>) {
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        if pressed(Modifiers::NONE, Key::ArrowLeft) {
            self.go(self.at.wrapping_sub(1));
        }
        if pressed(Modifiers::NONE, Key::ArrowRight) {
            self.go(self.at + 1);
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
        if copies {
            self.take(false, orders);
        }
    }

    /// Hears the key that saves, which the window has another use for elsewhere.
    pub fn saves(&mut self, ui: &Ui, orders: &mut Vec<Order>) {
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::S)) {
            self.take(true, orders);
        }
    }

    fn go(&mut self, to: usize) {
        if to < self.items.len() && to != self.at {
            (self.at, self.view, self.settles) = (to, View::FITTED, false);
            (self.chart, self.told) = (None, None);
        }
    }

    fn step(&mut self, by: f32) {
        (self.view, self.settles) = (self.view.around(self.view.scale + by, Vec2::ZERO), true);
    }

    fn take(&mut self, saves: bool, orders: &mut Vec<Order>) {
        let (seen, name) = &self.items[self.at];
        orders.push(Order::Take(seen.clone(), name.clone(), saves));
        self.told = None;
    }

    /// The picture, and what the pointer does with it. Returns whether what is around it was pressed.
    fn stage(&mut self, ui: &Ui, set: &Setter, stage: Rect, fitted: Option<(Vec2, Vec2)>, menu: bool) -> bool {
        let name = &self.items[self.at].1;
        // It takes no keyboard: its keys are heard wherever that is.
        let held = ui.interact(stage, ui.scope_id().with("stage"), Sense::click_and_drag() - Sense::FOCUSABLE);
        held.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
        let Some((_, fitted)) = fitted else {
            return held.clicked();
        };
        let from = |at: Pos2| at - stage.center();
        if let Some(at) = held.hover_pos().filter(|_| !menu) {
            let (by, pinch) = ui.input(|input| (input.smooth_scroll_delta(), input.zoom_delta()));
            if pinch != 1.0 || by.y != 0.0 && by.y.abs() >= by.x.abs() {
                let scale = self.view.scale * pinch * if pinch == 1.0 { (by.y / NOTCH).exp() } else { 1.0 };
                (self.view, self.settles) = (self.view.around(scale, from(at)), false);
            } else if by.x != 0.0 {
                self.view.by.x += by.x;
                self.settles = false;
            }
        }
        if held.dragged() && self.view.scale > 1.0 {
            self.view.by += held.drag_delta();
            self.settles = false;
        }
        self.view = self.view.bounded(fitted, stage.size());
        let shown = self.settled(ui);
        let place = Rect::from_center_size(stage.center() + shown.by, fitted * shown.scale);
        self.paint(ui, set, stage, place);
        let on = held.interact_pointer_pos().or_else(|| held.hover_pos()).filter(|at| place.contains(*at));
        if held.hovered() {
            ui.set_cursor_icon(match on {
                None => CursorIcon::ZoomOut,
                Some(_) if self.view.scale <= 1.0 => CursorIcon::Default,
                Some(_) if held.dragged() => CursorIcon::Grabbing,
                Some(_) => CursorIcon::Grab,
            });
        }
        if let Some(at) = on.filter(|_| held.double_clicked()) {
            (self.view, self.settles) = (self.view.turned(from(at)).bounded(fitted, stage.size()), true);
        }
        held.clicked() && on.is_none() && !menu
    }

    /// Where it is on its way to where it goes.
    fn settled(&self, ui: &Ui) -> View {
        let time = if self.settles { SETTLE } else { 0.0 };
        let id = ui.scope_id().with(("view", self.at));
        let to = |name, value| ui.ctx().animate_value_with_time(id.with(name), value, time);
        let View { scale, by } = self.view;
        View { scale: to("scale", scale), by: vec2(to("x", by.x), to("y", by.y)) }
    }

    fn paint(&mut self, ui: &Ui, set: &Setter, stage: Rect, place: Rect) {
        let painter = ui.painter().with_clip_rect(stage);
        match &self.items[self.at].0 {
            Seen::Picture(picture) => {
                if let Some(Held::There(texture, _)) = picture.held(ui.ctx()) {
                    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                    let shape = RectShape::filled(place, CornerRadius::same(RADIUS_MD), Color32::WHITE);
                    painter.add(shape.with_texture(texture.id(), whole));
                }
            }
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
        }
    }
}

/// So many points of a wheel bring it nearer by the base of the logarithm.
const NOTCH: f32 = 180.0;

/// The pictures of a conversation, in the order they are read.
fn gallery(open: &Conversation) -> Vec<(Seen, String)> {
    let messages = open.messages.iter();
    let parts =
        messages.flat_map(|message| message.parts.iter().enumerate().map(|(at, part)| (message.head.id, at, part)));
    let seen = |(message, part, of): (MessageId, usize, &Part)| {
        let name = match of {
            Part::Image(image) => image.alt.clone().unwrap_or_else(|| picture_name(None, &image.mime_type)),
            Part::Artifact(file) if IMAGES.contains(&&*file.mime_type) => file.name.clone(),
            Part::File(file) if IMAGES.contains(&&*file.mime_type) => {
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
