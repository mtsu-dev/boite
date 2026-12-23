//! What a page beside the conversations is made of: a title over a card, lines with a control
//! at their end, and what a person writes in them.

mod pick;

use crate::{
    app::{Order, View},
    logo,
    sheet::{Look, Setter, press, spinner},
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
};
use egui::{
    AsIdSalt, Color32, Frame, Id, Key, Margin, Rect, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui,
    UiBuilder, WidgetInfo, epaint::RectShape, pos2, vec2,
};
use std::{collections::HashMap, mem};

/// The column of a page, and the room beside it that a narrow window leaves.
pub const WIDE: f32 = 920.0;
const GUTTER: f32 = 32.0;
const PAD: f32 = 20.0;
const LINE: f32 = 64.0;
/// What the name of a field needs beside it. With less, it goes over the field.
const NAMED: f32 = 240.0;
pub const CONTROL: f32 = 36.0;
const SURE: Text = Text("Confirm: {}", "Confirmer\u{a0}: {}");
/// The size of what names a line.
pub const TEXT_HEAD: f32 = 15.0;

/// A field for who does not see it: its name, and what is in it.
pub fn named(name: &str, text: &str) -> WidgetInfo {
    let mut info = WidgetInfo::text_edit(true, text, text, name);
    info.label = Some(name.into());
    info
}

/// What is being written in the fields of a page, until it is taken.
pub type Written = HashMap<Id, String>;

pub struct Form<'a> {
    pub ui: &'a mut Ui,
    pub view: View<'a>,
    pub written: &'a mut Written,
    pub orders: &'a mut Vec<Order>,
    /// The next line begins its card: nothing parts it from what is above.
    first: bool,
}

/// A page that scrolls in its place, in a column of this width at most.
pub fn page(
    ui: &mut Ui,
    view: View,
    (place, wide, id): (Rect, f32, impl AsIdSalt),
    (written, orders): (&mut Written, &mut Vec<Order>),
    inside: impl FnOnce(&mut Form),
) {
    let place = place.shrink(1.0);
    ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("page"), |ui| {
        ui.set_clip_rect(place);
        ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
            let width = wide.min(place.width() - 2.0 * GUTTER);
            let mut column = ui.available_rect_before_wrap();
            column.min.x = place.center().x - width / 2.0;
            column.max.x = column.min.x + width;
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.add_space(GUTTER);
                inside(&mut Form { ui, view, written, orders, first: true });
                ui.add_space(GUTTER);
            });
        });
    });
}

impl Form<'_> {
    /// The title of the page, and beside it where what it sets applies.
    pub fn title(&mut self, title: &str, scope: &str) {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let title = set.text(title, Theme::text(Face::Title, 28.0, theme.foreground), self.ui.available_width());
        let after = title.size().x + 12.0;
        let rect = self.words(title, 0.0);
        if !scope.is_empty() {
            let scope = set.line(scope, Theme::text(Face::Text, TEXT_META, theme.muted), rect.width() - after - 24.0);
            let size = scope.size() + vec2(20.0, 6.0);
            let chip = Rect::from_min_size(pos2(rect.left() + after, rect.center().y - size.y / 2.0), size);
            let edge = Theme::hairline(theme.border);
            self.ui.painter().rect_stroke(chip, size.y / 2.0, edge, StrokeKind::Inside);
            let said = self.ui.interact(chip, self.ui.scope_id().with("scope"), Sense::hover());
            said.widget_info(|| WidgetInfo::labeled(Role::Label, true, scope.text()));
            self.ui.painter().galley(chip.min + vec2(10.0, 3.0), scope, theme.muted);
        }
        self.ui.add_space(12.0);
    }

    /// Puts a text on the page, that far from its edge. A person can select it.
    fn words(&mut self, galley: std::sync::Arc<egui::Galley>, inset: f32) -> Rect {
        let rect = self.ui.allocate_exact_size(vec2(self.ui.available_width(), galley.size().y), Sense::hover()).0;
        let place = Rect::from_min_size(rect.min + vec2(inset, 0.0), galley.size());
        let said = self.ui.interact(place, self.ui.next_auto_id(), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text()));
        self.ui.skip_ahead_auto_ids(1);
        self.ui.painter().galley(place.min, galley, Color32::PLACEHOLDER);
        rect
    }

    /// A card and its title, with the lines that `inside` puts in it.
    pub fn card(&mut self, title: &str, inside: impl FnOnce(&mut Form)) {
        let set = self.view.set;
        if !title.is_empty() {
            self.ui.add_space(8.0);
            self.words(set.line(title, Theme::text(Face::Title, TEXT_TITLE, set.theme.foreground), WIDE), PAD);
            self.ui.add_space(8.0);
        }
        let ground = self.ui.painter().add(Shape::Noop);
        let (top, width) = (self.ui.cursor().min, self.ui.available_width());
        let Self { ui, view, written, orders, .. } = self;
        inside(&mut Form { ui, view: *view, written, orders, first: true });
        let rect = Rect::from_min_max(top, pos2(top.x + width, self.ui.cursor().top()));
        let edge = Theme::hairline(set.theme.border);
        // White is what stands out on a light page.
        let fill = if set.theme.is_dark() { set.theme.card } else { set.theme.surface_2 };
        self.ui.painter().set(ground, RectShape::new(rect, RADIUS_LG, fill, edge, StrokeKind::Inside));
        self.ui.add_space(24.0);
    }

    /// The room of a line this tall, and what parts it from the one above.
    pub fn room(&mut self, tall: f32) -> Rect {
        let rect = self.ui.allocate_exact_size(vec2(self.ui.available_width(), tall), Sense::hover()).0;
        if !mem::replace(&mut self.first, false) {
            let line = rect.shrink2(vec2(PAD, 0.0)).x_range();
            self.ui.painter().hline(line, rect.top(), Theme::hairline(self.view.set.theme.border));
        }
        rect.shrink2(vec2(PAD, 0.0))
    }

    /// A line: its name, what it is for under it, and the room of a control this wide at its end.
    pub fn line(&mut self, name: &str, about: &str, wide: f32) -> Rect {
        self.told(name, about, "", wide)
    }

    /// The same, with a few words under its name.
    pub fn told(&mut self, name: &str, about: &str, under: &str, wide: f32) -> Rect {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let room = self.ui.available_width() - 2.0 * PAD - wide - 60.0;
        let title = set.text(name, Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), room);
        let about = [about, under].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
        let under =
            (!about.is_empty()).then(|| set.text(&about, Theme::text(Face::Text, TEXT_META, theme.subtle), room));
        let tall = title.size().y + under.as_ref().map_or(0.0, |under| under.size().y + 2.0);
        let rect = self.room((tall + 24.0).max(LINE));
        let mut at = pos2(rect.left(), rect.center().y - tall / 2.0);
        let words = under.map(|galley| (&*about, galley, theme.subtle));
        let title = (!name.is_empty()).then_some((name, title, theme.foreground));
        for (text, galley, ink) in [title, words].into_iter().flatten() {
            let id = self.ui.scope_id().with(("line", name, text));
            let said = self.ui.interact(Rect::from_min_size(at, galley.size()), id, Sense::hover());
            said.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
            let below = galley.size().y + 2.0;
            self.ui.painter().galley(at, galley, ink);
            at.y += below;
        }
        Rect::from_min_max(pos2(rect.right() - wide, rect.top()), rect.max)
    }

    /// Lines of their own, that a person may change or only read. The id tells them from the same ones of another.
    pub fn part(&mut self, id: impl AsIdSalt, may: bool, inside: impl FnOnce(&mut Form)) {
        let Self { ui, view, written, orders, first } = self;
        let first = mem::replace(first, false);
        ui.push_id(id, |ui| {
            ui.add_enabled_ui(may, |ui| inside(&mut Form { ui, view: *view, written, orders, first }));
        });
    }

    /// A line that is on or off. Says whether the person wants the other.
    pub fn switch(&mut self, name: &str, about: &str, on: bool) -> bool {
        let rect = self.line(name, about, 48.0);
        switch(self.ui, self.view.set, rect.center(), name, on)
    }

    /// A field of several lines under its name.
    pub fn prose(&mut self, name: &str, about: &str, value: &str, hint: &str) -> Option<String> {
        self.under(name, about, value, Field { hint, tall: true, ..Field::default() })
    }

    /// A field as wide as the page, with its name over it.
    fn under(&mut self, name: &str, about: &str, value: &str, look: Field) -> Option<String> {
        self.line(name, about, 0.0);
        self.first = true;
        let place = self.room(16.0 + if look.tall { 96.0 } else { CONTROL });
        self.write(place.with_max_y(place.bottom() - 16.0), name, value, look)
    }

    /// A field at the end of a line. Gives what was written once the person is done with it: by Enter, or by leaving.
    pub fn field(&mut self, name: &str, about: &str, value: &str, look: Field) -> Option<String> {
        if self.ui.available_width() < look.wide + NAMED {
            return self.under(name, about, value, look);
        }
        let rect = self.line(name, about, look.wide + if look.unit.is_empty() { 0.0 } else { 70.0 });
        if !look.unit.is_empty() {
            let set = self.view.set;
            let unit = set.line(look.unit, Theme::text(Face::Text, TEXT_META, set.theme.muted), 64.0);
            let at = pos2(rect.left() + look.wide + 8.0, rect.center().y - unit.size().y / 2.0);
            self.ui.painter().galley(at, unit, set.theme.muted);
        }
        let place = Rect::from_min_size(pos2(rect.left(), rect.center().y - CONTROL / 2.0), vec2(look.wide, CONTROL));
        self.write(place, name, value, look)
    }

    /// The field itself, for who has another place for it.
    pub fn write(&mut self, place: Rect, name: &str, value: &str, look: Field) -> Option<String> {
        let theme = self.view.set.theme;
        let id = self.key(name);
        let held = self.ui.memory(|memory| memory.has_focus(id));
        let mut text = self.written.get(&id).cloned().unwrap_or_else(|| value.into());
        let edge = if held { theme.composer_focus } else { theme.edge };
        self.ui.painter().rect(place, RADIUS_MD, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
        let middle = Theme::text(Face::Text, TEXT_BODY, theme.foreground);
        let edit = if look.tall { TextEdit::multiline(&mut text) } else { TextEdit::singleline(&mut text) };
        let edit = edit
            .id(id)
            .font(middle.font_id)
            .text_color(theme.foreground)
            .hint_text(egui::RichText::new(look.hint).color(theme.suggestion))
            .password(look.secret)
            .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 8)));
        let inside = if look.tall { place.shrink2(vec2(0.0, 2.0)) } else { place };
        let said = {
            let align = if look.tall { egui::Align2::LEFT_TOP } else { egui::Align2::LEFT_CENTER };
            // The page goes on under the line, not under the field.
            self.ui.place(inside, edit.desired_width(place.width()).min_size(inside.size()).align(align))
        };
        said.widget_info(|| match look.secret {
            true => WidgetInfo { role: Role::PasswordInput, ..named(name, "") },
            false => named(name, &text),
        });
        if said.changed() {
            self.written.insert(id, text);
        }
        let left = said.lost_focus() && !self.ui.input(|input| input.key_pressed(Key::Escape));
        let written = said.lost_focus().then(|| self.written.remove(&id)).flatten();
        written.filter(|text| left && text != value)
    }

    /// A line whose end is a button.
    pub fn button(&mut self, name: &str, about: &str, does: &str, look: Look) -> bool {
        let wide = button_wide(self.view.set, does);
        let rect = self.line(name, about, wide);
        button(self.ui, self.view.set, rect, (name, does), look)
    }

    /// The same with a few words under its name.
    pub fn does(&mut self, name: &str, under: &str, does: &str) -> bool {
        let rect = self.told(name, "", under, button_wide(self.view.set, does));
        button(self.ui, self.view.set, rect, (name, does), Look::Bare)
    }

    /// The same for what cannot be taken back: the button asks once more before it does it.
    pub fn sure(&mut self, name: &str, does: &str) -> bool {
        let rect = self.line(name, "", sure_wide(self.ui, self.view.set, (name, does)));
        sure_button(self.ui, self.view.set, rect, (name, does))
    }

    /// What is being written in a field and not yet taken.
    pub fn held(&self, name: &str) -> Option<&str> {
        self.written.get(&self.key(name)).map(|text| &**text)
    }

    /// Two parts of a page may have a field of the same name.
    fn key(&self, name: &str) -> Id {
        self.ui.scope_id().with(("field", name))
    }

    /// A line that opens what is known of something, with the logo of its agent. Says whether it is open.
    pub fn fold(&mut self, provider: &str, name: &str, under: &str) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let id = self.ui.scope_id().with(("fold", provider, name));
        let open = self.ui.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
        let rect = self.room(LINE);
        let pressed = press(self.ui, id, rect.expand2(vec2(PAD - 1.0, -1.0)), name, Look::Bare, theme);
        self.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
        if pressed.clicked() {
            self.ui.data_mut(|data| data.insert_temp(id, !open));
        }
        logo::show(self.ui, set, provider, name, rect.left_center() + vec2(12.0, 0.0), 24.0);
        let wide = rect.width() - 80.0;
        let name = set.line(name, Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), wide);
        let under = set.line(under, Theme::text(Face::Text, TEXT_META, theme.subtle), wide);
        let at = rect.left_center() + vec2(40.0, -(name.size().y + under.size().y) / 2.0);
        self.ui.painter().galley(at + vec2(0.0, name.size().y), under, theme.subtle);
        self.ui.painter().galley(at, name, theme.foreground);
        let chevron = set.icon(if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, theme.muted);
        self.ui.painter().galley(rect.right_center() - vec2(20.0, chevron.size().y / 2.0), chevron, theme.muted);
        open
    }

    /// A line that only says something.
    pub fn fact(&mut self, name: &str, value: &str) {
        let set = self.view.set;
        let value = set.line(value, Theme::text(Face::Text, TEXT_BODY, set.theme.muted), 480.0);
        let rect = self.line(name, "", value.size().x);
        self.ui.painter().galley(pos2(rect.left(), rect.center().y - value.size().y / 2.0), value, set.theme.muted);
    }

    /// A paragraph in the place of the lines: there is none, or something went wrong.
    pub fn note(&mut self, text: &str, ink: Color32) {
        let set = self.view.set;
        let text = set.text(text, Theme::text(Face::Text, TEXT_META, ink), self.ui.available_width() - 2.0 * PAD);
        let rect = self.room(text.size().y + 32.0);
        let said = self.ui.interact(rect, self.ui.scope_id().with(("note", text.text())), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.text()));
        self.ui.painter().galley(rect.left_center() - vec2(0.0, text.size().y / 2.0), text, ink);
    }

    /// What was asked is not there yet.
    pub fn wait(&mut self) {
        let rect = self.room(LINE);
        spinner(self.ui, rect.center(), 6.0, self.view.set.theme.accent_text);
    }
}

/// How a field looks, and what it says while it is empty.
#[derive(Clone, Copy)]
pub struct Field<'a> {
    pub wide: f32,
    pub hint: &'a str,
    pub unit: &'a str,
    /// What is written shows as dots, and is said nowhere.
    pub secret: bool,
    /// It has several lines.
    pub tall: bool,
}

impl Default for Field<'_> {
    fn default() -> Self {
        Self { wide: 280.0, hint: "", unit: "", secret: false, tall: false }
    }
}

pub fn switch(ui: &Ui, set: &Setter, center: egui::Pos2, name: &str, on: bool) -> bool {
    let theme = set.theme;
    let rect = Rect::from_center_size(center, vec2(48.0, 28.0));
    let pressed = ui.interact(rect, ui.scope_id().with(("switch", name)), Sense::click());
    pressed.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, name));
    let way = ui.ctx().animate_bool_with_time(pressed.id, on, 0.15);
    let painter = ui.painter();
    let rim = Stroke::new(2.0, theme.switch_rim.lerp_to_gamma(theme.foreground, way));
    painter.rect(rect, 14, theme.surface_3.lerp_to_gamma(theme.foreground, way), rim, StrokeKind::Inside);
    let knob = rect.left_center() + vec2(14.0 + 20.0 * way, 0.0);
    painter.circle_filled(knob, 10.0, theme.subtle.lerp_to_gamma(theme.background, way));
    if pressed.has_focus() {
        painter.rect_stroke(rect.expand(2.0), 16, Stroke::new(2.0, theme.accent), StrokeKind::Outside);
    }
    if pressed.hovered() {
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    pressed.clicked()
}

/// What a button that asks once more says now, and whether it was pressed before.
fn asks(ui: &Ui, set: &Setter, (of, does): (&str, &str)) -> (Id, bool, String) {
    let id = ui.scope_id().with(("sure", of, does));
    let asked = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
    (id, asked, if asked { set.words.fill(SURE, does) } else { does.into() })
}

pub fn sure_wide(ui: &Ui, set: &Setter, what: (&str, &str)) -> f32 {
    button_wide(set, &asks(ui, set, what).2)
}

/// A button for what cannot be taken back: it asks once more before it does it.
pub fn sure_button(ui: &Ui, set: &Setter, place: Rect, what: (&str, &str)) -> bool {
    let (id, asked, does) = asks(ui, set, what);
    let pressed = button(ui, set, place, (what.0, &does), if asked { Look::Outline } else { Look::Bare });
    if pressed {
        ui.data_mut(|data| data.insert_temp(id, !asked));
    }
    pressed && asked
}

fn button_ink(theme: &Theme, look: Look) -> Color32 {
    if look == Look::Primary { theme.accent_ink } else { theme.foreground }
}

pub fn button_wide(set: &Setter, name: &str) -> f32 {
    set.line(name, Theme::text(Face::Medium, TEXT_BODY, Color32::WHITE), f32::INFINITY).size().x + 32.0
}

/// A button in the middle of its place, as wide as it. `of` tells it from the same one of another line.
pub fn button(ui: &Ui, set: &Setter, place: Rect, (of, name): (&str, &str), look: Look) -> bool {
    let place = Rect::from_center_size(place.center(), vec2(place.width(), CONTROL.min(place.height())));
    let pressed = press(ui, ui.scope_id().with(("button", of, name)), place, name, look, set.theme);
    let ink = button_ink(set.theme, look);
    let said = set.line(name, Theme::text(Face::Medium, TEXT_BODY, ink), f32::INFINITY);
    ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
    pressed.clicked()
}
