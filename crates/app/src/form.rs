//! What a page beside the conversations is made of: a title over a card, lines with a control
//! at their end, and what a person writes in them.

mod button;
mod field;
mod pick;

pub use button::{button, button_wide, sure_button, sure_wide, switch};
pub use field::{Field, Written, named};

use crate::{
    app::{Order, View},
    logo,
    sheet::{Look, icon_button, press, spinner},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
    tip,
};
use egui::{
    AsIdSalt, Color32, Pos2, Rect, Role, ScrollArea, Sense, Shape, StrokeKind, Ui, UiBuilder, WidgetInfo,
    epaint::RectShape, pos2, vec2,
};
use std::mem;

/// The column of a page, and the room beside it that a narrow window leaves.
pub const WIDE: f32 = 920.0;
const GUTTER: f32 = 32.0;
const PAD: f32 = 20.0;
const LINE: f32 = 64.0;
pub const CONTROL: f32 = 36.0;
/// The size of what names a line.
pub const TEXT_HEAD: f32 = 15.0;

pub struct Form<'a> {
    pub ui: &'a mut Ui,
    pub view: View<'a>,
    pub written: &'a mut Written,
    pub orders: &'a mut Vec<Order>,
    /// The next line begins its card: nothing parts it from what is above.
    first: bool,
    /// What the `i` of the next title or line says.
    tip: Vec<(&'static str, &'static str)>,
    /// What the button at the end of the next title is called, and what it asks once more.
    again: Option<(&'static str, Order)>,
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
                inside(&mut Form::new(ui, view, (written, orders), true));
                ui.add_space(GUTTER);
            });
        });
    });
}

impl<'a> Form<'a> {
    fn new(
        ui: &'a mut Ui,
        view: View<'a>,
        (written, orders): (&'a mut Written, &'a mut Vec<Order>),
        first: bool,
    ) -> Self {
        Self { ui, view, written, orders, first, tip: Vec::new(), again: None }
    }

    /// Puts an explanation behind the `i` of the title or of the line that comes next.
    pub fn about(&mut self, text: &'static str) {
        self.explain([("", text)]);
    }

    /// The same with several things to say, each of what it names.
    pub fn explain(&mut self, said: impl IntoIterator<Item = (&'static str, &'static str)>) {
        self.tip.extend(said);
    }

    /// Puts a button at the end of the title that comes next, which asks once more for what is under it.
    pub fn again(&mut self, name: &'static str, order: Order) {
        self.again = Some((name, order));
    }

    /// The `i` of what stands before it, when there is something to say. Says how much room it took.
    fn tip(&mut self, left: Pos2, topic: &str) -> f32 {
        let said = mem::take(&mut self.tip);
        if said.is_empty() {
            return 0.0;
        }
        tip::show(self.ui, self.view.set, left, topic, &said);
        tip::ROOM
    }

    /// The title of the page, and beside it where what it sets applies.
    pub fn title(&mut self, title: &str, scope: &str) {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let said = set.text(title, Theme::text(Face::Title, 28.0, theme.foreground), self.ui.available_width());
        let after = said.size().x;
        let rect = self.words(said, 0.0);
        let after = after + self.tip(pos2(rect.left() + after, rect.center().y), title) + 12.0;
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
            let said = set.line(title, Theme::text(Face::Title, TEXT_TITLE, set.theme.foreground), WIDE);
            let after = PAD + said.size().x;
            let head = self.words(said, PAD);
            self.tip(pos2(head.left() + after, head.center().y), title);
            if let Some((name, order)) = self.again.take() {
                let end = head.right_center() - vec2(PAD, 0.0);
                if icon_button(self.ui, set, end, icon::REFRESH, 14.0, name, true) {
                    self.orders.push(order);
                }
            }
            self.ui.add_space(8.0);
        }
        let ground = self.ui.painter().add(Shape::Noop);
        let (top, width) = (self.ui.cursor().min, self.ui.available_width());
        let Self { ui, view, written, orders, .. } = self;
        inside(&mut Form::new(ui, *view, (written, orders), true));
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
        let mark = if self.tip.is_empty() { 0.0 } else { tip::ROOM };
        let room = self.ui.available_width() - 2.0 * PAD - wide - 60.0 - mark;
        let title = set.text(name, Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), room);
        let about = [about, under].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
        let under =
            (!about.is_empty()).then(|| set.text(&about, Theme::text(Face::Text, TEXT_META, theme.subtle), room));
        let tall = title.size().y + under.as_ref().map_or(0.0, |under| under.size().y + 2.0);
        let rect = self.room((tall + 24.0).max(LINE));
        let mut at = pos2(rect.left(), rect.center().y - tall / 2.0);
        self.tip(at + vec2(title.size().x, title.size().y / 2.0), name);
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
        let Self { ui, view, written, orders, first, .. } = self;
        let first = mem::replace(first, false);
        ui.push_id(id, |ui| {
            ui.add_enabled_ui(may, |ui| inside(&mut Form::new(ui, *view, (written, orders), first)));
        });
    }

    /// A line that is on or off. Says whether the person wants the other.
    pub fn switch(&mut self, name: &str, about: &str, on: bool) -> bool {
        let rect = self.line(name, about, 48.0);
        switch(self.ui, self.view.set, rect.center(), name, on)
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

    /// A line that opens what is known of something, with the logo of its agent. Says whether it is open.
    pub fn fold(&mut self, provider: &str, name: &str, under: &str) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let rect = self.room(LINE);
        let open = self.opens(("fold", provider, name), rect, name);
        logo::show(self.ui, set, provider, name, rect.left_center() + vec2(12.0, 0.0), 24.0);
        let wide = rect.width() - 80.0;
        let name = set.line(name, Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), wide);
        let under = set.line(under, Theme::text(Face::Text, TEXT_META, theme.subtle), wide);
        let at = rect.left_center() + vec2(40.0, -(name.size().y + under.size().y) / 2.0);
        self.ui.painter().galley(at + vec2(0.0, name.size().y), under, theme.subtle);
        self.ui.painter().galley(at, name, theme.foreground);
        open
    }

    /// A line that opens the rest of a list. Says whether it is open.
    pub fn unfold(&mut self, name: &str) -> bool {
        let set = self.view.set;
        let rect = self.room(CONTROL);
        let open = self.opens(("rest", name), rect, name);
        let name = set.line(name, Theme::text(Face::Text, TEXT_META, set.theme.muted), rect.width() - 40.0);
        self.ui.painter().galley(rect.left_center() - vec2(0.0, name.size().y / 2.0), name, set.theme.muted);
        open
    }

    /// A press on the whole line opens it or shuts it, and its chevron says which it is.
    fn opens(&mut self, id: impl std::hash::Hash + std::fmt::Debug, rect: Rect, name: &str) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let id = self.ui.scope_id().with(id);
        let open = self.ui.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
        let pressed = press(self.ui, id, rect.expand2(vec2(PAD - 1.0, -1.0)), name, Look::Bare, theme);
        self.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
        if pressed.clicked() {
            self.ui.data_mut(|data| data.insert_temp(id, !open));
        }
        let chevron = set.icon(if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, theme.muted);
        self.ui.painter().galley(rect.right_center() - vec2(20.0, chevron.size().y / 2.0), chevron, theme.muted);
        open
    }

    /// A line that only says something.
    pub fn fact(&mut self, name: &str, value: &str) {
        self.outcome(name, "", (value, self.view.set.theme.muted));
    }

    /// The same of something that ended in some way, with a few words under it.
    pub fn outcome(&mut self, name: &str, under: &str, (value, ink): (&str, Color32)) {
        let value = self.view.set.line(value, Theme::text(Face::Text, TEXT_BODY, ink), 480.0);
        let rect = self.told(name, "", under, value.size().x);
        self.ui.painter().galley(pos2(rect.left(), rect.center().y - value.size().y / 2.0), value, ink);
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
