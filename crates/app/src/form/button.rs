//! What a person presses at the end of a line: a switch, a button, and the one that asks once more.

use super::{CONTROL, Form};
use crate::{
    sheet::{Look, Setter, press},
    texts::{PLAIN_LINK, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme},
};
use api::core::Overheard;
use egui::{
    Color32, Id, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    epaint::RectShape, pos2, vec2,
};

const SURE: Text = Text("Confirm: {}", "Confirmer\u{a0}: {}");

pub fn switch(ui: &Ui, set: &Setter, center: Pos2, name: &str, on: bool) -> bool {
    switch_of(ui, set, Rect::from_center_size(center, SWITCH), name, on)
}

/// How large one is on a page, and in a small card.
const SWITCH: Vec2 = vec2(48.0, 28.0);
const SWITCH_SMALL: Vec2 = vec2(36.0, 22.0);

/// The same, as large as its place.
fn switch_of(ui: &Ui, set: &Setter, rect: Rect, name: &str, on: bool) -> bool {
    let theme = set.theme;
    let pressed = ui.interact(rect, ui.scope_id().with(("switch", name)), Sense::click());
    pressed.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, name));
    let way = crate::motion::turn(ui.ctx(), pressed.id, on);
    track(ui.painter(), theme, rect, way);
    if pressed.has_focus() {
        let half = rect.height() / 2.0;
        ui.painter().rect_stroke(rect.expand(2.0), half + 2.0, Stroke::new(2.0, theme.accent), StrokeKind::Outside);
    }
    if pressed.hovered() {
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    pressed.clicked()
}

/// What a switch looks like, `way` of it done.
pub fn track(painter: &Painter, theme: &Theme, rect: Rect, way: f32) {
    painter.extend(tracked(theme, rect, way));
}

/// The same, for who draws it later.
pub fn tracked(theme: &Theme, rect: Rect, way: f32) -> [Shape; 2] {
    let half = rect.height() / 2.0;
    let rim = Stroke::new((half / 7.0).max(1.0), theme.switch_rim.lerp_to_gamma(theme.foreground, way));
    let ground = theme.surface_3.lerp_to_gamma(theme.foreground, way);
    let knob = rect.left_center() + vec2(half + (rect.width() - 2.0 * half) * way, 0.0);
    let ink = theme.subtle.lerp_to_gamma(theme.background, way);
    [
        Shape::Rect(RectShape::new(rect, half, ground, rim, StrokeKind::Inside)),
        Shape::circle_filled(knob, half - half.min(12.0) / 3.0, ink),
    ]
}

/// What a button that asks once more says now, and whether it was pressed before. It forgets as soon as it is not drawn.
fn asks(ui: &Ui, set: &Setter, (of, does): (&str, &str)) -> (Id, bool, String) {
    let id = ui.scope_id().with(("sure", of, does));
    let now = ui.ctx().cumulative_pass_nr();
    let asked = ui.data_mut(|data| {
        let asked = data.get_temp::<u64>(id).is_some_and(|last| last + 1 >= now);
        if asked {
            data.insert_temp(id, now);
        }
        asked
    });
    (id, asked, if asked { set.words.fill(SURE, does) } else { does.into() })
}

/// Whether a press on it is the answer. The second half of a double click is none.
fn answers(ui: &Ui, (id, asked): (Id, bool), pressed: &Response) -> bool {
    if !pressed.clicked() || (asked && (pressed.double_clicked() || pressed.triple_clicked())) {
        return false;
    }
    let now = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|data| match asked {
        true => data.remove::<u64>(id),
        false => drop(data.insert_temp(id, now)),
    });
    asked
}

pub fn sure_wide(ui: &Ui, set: &Setter, what: (&str, &str)) -> f32 {
    button_wide(set, &asks(ui, set, what).2)
}

/// A button for what cannot be taken back: it asks once more before it does it.
pub fn sure_button(ui: &Ui, set: &Setter, place: Rect, what: (&str, &str)) -> bool {
    let (id, asked, does) = asks(ui, set, what);
    let pressed = pressed(ui, set, place, (what.0, &does), if asked { Look::Outline } else { Look::Bare });
    answers(ui, (id, asked), &pressed)
}

/// How wide the next one is.
pub fn sure_sign_wide(ui: &Ui, set: &Setter, what: (&str, &str)) -> f32 {
    if asks(ui, set, what).1 { sure_wide(ui, set, what) } else { CONTROL }
}

/// The same as a sign that says its name once it is pressed, for a list where each line has one.
pub fn sure_sign(ui: &Ui, set: &Setter, place: Rect, what: (&str, &str), sign: char) -> bool {
    let (id, asked, _) = asks(ui, set, what);
    if asked {
        return sure_button(ui, set, place, what);
    }
    let center = place.right_center() - vec2(CONTROL / 2.0, 0.0);
    let named = ui.scope_id().with(("button", what.0, what.1));
    let pressed =
        press(ui, named, Rect::from_center_size(center, vec2(CONTROL, CONTROL)), what.1, Look::Bare, set.theme);
    let mark = set.icon(sign, 16.0, set.theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, set.theme.muted);
    answers(ui, (id, false), &pressed.on_hover_text(what.1))
}

fn button_ink(theme: &Theme, look: Look) -> Color32 {
    if look == Look::Primary { theme.accent_ink } else { theme.foreground }
}

pub fn button_wide(set: &Setter, name: &str) -> f32 {
    set.line(name, Theme::text(Face::Medium, TEXT_BODY, Color32::WHITE), f32::INFINITY).size().x + 32.0
}

/// A button in the middle of its place, as wide as it. `of` tells it from the same one of another line.
pub fn button(ui: &Ui, set: &Setter, place: Rect, what: (&str, &str), look: Look) -> bool {
    pressed(ui, set, place, what, look).clicked()
}

fn pressed(ui: &Ui, set: &Setter, place: Rect, (of, name): (&str, &str), look: Look) -> Response {
    let place = Rect::from_center_size(place.center(), vec2(place.width(), CONTROL.min(place.height())));
    let pressed = press(ui, ui.scope_id().with(("button", of, name)), place, name, look, set.theme);
    let ink = button_ink(set.theme, look);
    let said = set.line(name, Theme::text(Face::Medium, TEXT_BODY, ink), f32::INFINITY);
    ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
    pressed
}

impl Form<'_> {
    /// A small button that ends there, maybe with a sign before its name. The next one ends before it.
    pub fn end(&mut self, right: &mut f32, middle: f32, what: (Option<char>, &str), look: Look) -> Response {
        self.end_in(right, (middle, f32::INFINITY), what, look)
    }

    fn end_in(
        &mut self,
        right: &mut f32,
        (middle, most): (f32, f32),
        (sign, name): (Option<char>, &str),
        look: Look,
    ) -> Response {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let ink = match look {
            Look::Primary => theme.accent_ink,
            Look::Outline | Look::Pill => theme.foreground,
            Look::Drawn | Look::Bare | Look::Link => theme.muted,
        };
        let said = set.line(name, Theme::text(Face::Text, TEXT_META, ink), most);
        let sign = sign.map(|sign| set.icon(sign, 14.0, ink));
        let before = if sign.is_some() { 20.0 } else { 0.0 };
        // The one that a line is there for is as tall as a button of a page.
        let tall = if look == Look::Primary { CONTROL } else { 32.0 };
        let size = vec2(said.size().x + before + if look == Look::Bare { 20.0 } else { 26.0 }, tall);
        let place = Rect::from_min_size(pos2(*right - size.x, middle - tall / 2.0), size);
        let pressed = press(self.ui, self.ui.scope_id().with(("end", name)), place, name, look, theme);
        let inset = (size.x - said.size().x - before) / 2.0;
        if let Some(sign) = sign {
            self.ui.painter().galley(place.left_center() + vec2(inset, -sign.size().y / 2.0), sign, ink);
        }
        self.ui.painter().galley(place.left_center() + vec2(inset + before, -said.size().y / 2.0), said, ink);
        *right = place.left() - 4.0;
        pressed
    }

    /// The one of them that ends or takes away something for good. It is asked about before it is drawn.
    pub fn end_red(&mut self, right: &mut f32, middle: f32, name: &str) -> Response {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let said = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.danger), f32::INFINITY);
        let place = Rect::from_min_max(pos2(*right - said.size().x - 26.0, middle - 16.0), pos2(*right, middle + 16.0));
        let pressed = press(self.ui, self.ui.scope_id().with(("red", name)), place, name, Look::Outline, theme);
        self.ui.painter().galley(place.center() - said.size() / 2.0, said, theme.danger);
        *right = place.left() - 8.0;
        pressed
    }

    /// The same that begins there. The next one begins after it.
    pub fn start(&mut self, left: &mut f32, middle: f32, what: (Option<char>, &str), look: Look) -> Response {
        self.start_in(left, (middle, f32::INFINITY), what, look)
    }

    /// The same whose name is cut where it is wider than `most`.
    pub fn start_in(
        &mut self,
        left: &mut f32,
        (middle, most): (f32, f32),
        what: (Option<char>, &str),
        look: Look,
    ) -> Response {
        let said = self.view.set.line(what.1, Theme::text(Face::Text, TEXT_META, Color32::WHITE), most);
        let before = if what.0.is_some() { 20.0 } else { 0.0 };
        let mut right = *left + said.size().x + before + if look == Look::Bare { 20.0 } else { 26.0 };
        *left = right + 4.0;
        self.end_in(&mut right, (middle, most), what, look)
    }

    /// How wide one of them is, without a sign.
    pub fn end_room(&self, name: &str) -> f32 {
        self.view.set.line(name, Theme::text(Face::Text, TEXT_META, Color32::WHITE), f32::INFINITY).size().x + 26.0
    }

    /// How wide the one that asks once more is while it asks, with its sign.
    pub fn sure_room(&self, does: &str) -> f32 {
        self.end_room(&self.view.set.words.fill(SURE, does)) + 20.0
    }

    /// The same for what cannot be taken back: it asks once more before it does it.
    pub fn start_sure(&mut self, left: &mut f32, middle: f32, sign: char, what: (&str, &str)) -> bool {
        let (id, asked, does) = asks(self.ui, self.view.set, what);
        let look = if asked { Look::Outline } else { Look::Bare };
        let pressed = self.start(left, middle, (Some(sign), &does), look);
        answers(self.ui, (id, asked), &pressed)
    }

    /// The same for what is answered by a credential, which the core gives to nobody whom anyone could overhear.
    pub fn start_secret(&mut self, left: &mut f32, middle: f32, sign: char, what: (&str, &str)) -> bool {
        if self.view.store.link != Some(Overheard::Anywhere) {
            return self.start_sure(left, middle, sign, what);
        }
        let why = self.view.set.words.say(PLAIN_LINK);
        self.part(("secret", what.1), false, |form| {
            form.start(left, middle, (Some(sign), what.1), Look::Bare).on_disabled_hover_text(why);
        });
        false
    }

    /// Whether the next one was pressed once: what it does can be said before the second time.
    pub fn is_asked(&self, what: (&str, &str)) -> bool {
        asks(self.ui, self.view.set, what).1
    }

    /// A few words at the end of a line, which are read and not pressed. What comes next ends before them.
    pub fn end_words(&mut self, right: &mut f32, middle: f32, (sign, text): (Option<char>, &str), ink: Color32) {
        let set = self.view.set;
        let said = set.line(text, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY);
        let left = *right - said.size().x;
        let place = Rect::from_min_size(pos2(left, middle - said.size().y / 2.0), said.size());
        let read = self.ui.interact(place, self.ui.scope_id().with(("words", text)), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
        self.ui.painter().galley(place.min, said, ink);
        *right = left;
        if let Some(sign) = sign {
            let sign = set.icon(sign, 15.0, ink);
            *right -= 20.0;
            self.ui.painter().galley(pos2(*right, middle - sign.size().y / 2.0), sign, ink);
        }
        *right -= 12.0;
    }
}

impl Form<'_> {
    /// A line that is on or off. Says whether the person wants the other.
    pub fn switch(&mut self, name: &str, about: &str, on: bool) -> bool {
        let size = if self.small { SWITCH_SMALL } else { SWITCH };
        let rect = self.line(name, about, size.x);
        switch_of(self.ui, self.view.set, Rect::from_center_size(rect.center(), size), name, on)
    }
}
