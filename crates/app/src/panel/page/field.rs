//! The fields of a surface: one that is sent, and one that narrows a list as it is typed.

use crate::{
    naming, phone,
    sheet::Setter,
    theme::{RADIUS_MD, Theme},
};
use egui::{
    Align2, FontId, Frame, Id, Key, Margin, Modifiers, Rect, RichText, Sense, StrokeKind, TextEdit, Ui, pos2, vec2,
};

/// Where the field with this hint has the keyboard.
pub fn field_id(hint: &str) -> Id {
    Id::unique(("panel field", hint))
}

/// Whether the keyboard is in an address.
pub struct Writes {
    pub on: bool,
    /// All of it is still to be chosen.
    chooses: bool,
}

impl Writes {
    pub const OFF: Self = Self { on: false, chooses: false };

    /// Follows it once the field was drawn, and says when the keyboard left it. All of the address is chosen when it
    /// comes, for another one to take its place: a click puts the caret somewhere in it for as long as it lasts.
    pub fn follow(&mut self, ui: &Ui, id: Id, text: &str) -> bool {
        let on = ui.memory(|memory| memory.has_focus(id));
        let was = std::mem::replace(&mut self.on, on);
        self.chooses = on && (self.chooses || !was);
        if self.chooses && !ui.input(|input| input.pointer.any_down()) {
            self.chooses = false;
            naming::take(ui.ctx(), id, text);
        }
        was && !on
    }
}

impl Default for Writes {
    fn default() -> Self {
        Self::OFF
    }
}

/// A field on one line at the edge of a surface. Says when Enter was pressed in it, with something written.
pub fn field(ui: &mut Ui, set: &Setter, place: Rect, (mark, hint): (char, &str), text: &mut String) -> bool {
    let (theme, id) = (set.theme, field_id(hint));
    ui.painter().rect(
        place,
        RADIUS_MD,
        theme.surface_2,
        Theme::hairline(theme.surface_2.blend(theme.edge)),
        StrokeKind::Inside,
    );
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(hint));
    let icon = set.icon(mark, 14.0, theme.muted);
    ui.painter().galley(pos2(place.left() + 10.0, place.center().y - icon.size().y / 2.0), icon, theme.muted);
    typed(ui, set, id, place.with_min_x(place.left() + 24.0), hint, text)
}

/// The same without a mark, among the rows of a surface.
pub fn line(ui: &mut Ui, set: &Setter, place: Rect, hint: &str, text: &mut String) -> bool {
    let (theme, id) = (set.theme, field_id(hint));
    ui.painter().rect(
        place,
        RADIUS_MD,
        theme.surface_2,
        Theme::hairline(theme.surface_2.blend(theme.edge)),
        StrokeKind::Inside,
    );
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(hint));
    typed(ui, set, id, place.with_min_x(place.left() + 3.0), hint, text)
}

/// The same with round ends, which leaves `foot` free at its own for a button.
pub fn pill(ui: &mut Ui, set: &Setter, (place, foot): (Rect, f32), hint: &str, text: &mut String) -> bool {
    let (theme, id) = (set.theme, field_id(hint));
    let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.muted } else { theme.border };
    ui.painter().rect(
        place,
        place.height() / 2.0,
        theme.surface_2,
        Theme::hairline(theme.surface_2.blend(edge)),
        StrokeKind::Inside,
    );
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(hint));
    let inside = Rect::from_min_max(place.min + vec2(7.0, 0.0), place.max - vec2(foot, 0.0));
    typed(ui, set, id, inside, hint, text)
}

/// The same without a mark, for what narrows a list as it is typed: `name` says more than what it shows. Escape empties
/// it.
pub fn filter(ui: &mut Ui, set: &Setter, place: Rect, (name, hint): (&str, &str), text: &mut String) {
    let (theme, id) = (set.theme, field_id(name));
    let had = ui.memory(|memory| memory.has_focus(id));
    if had && !text.is_empty() && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        text.clear();
    }
    ui.painter().rect(
        place,
        RADIUS_MD,
        theme.surface_2,
        Theme::hairline(theme.surface_2.blend(theme.edge)),
        StrokeKind::Inside,
    );
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(name));
    typed(ui, set, id, place, hint, text);
    ui.interact(place, id.with("tip"), Sense::hover()).on_hover_text(name);
}

fn typed(ui: &mut Ui, set: &Setter, id: Id, place: Rect, hint: &str, text: &mut String) -> bool {
    let theme = set.theme;
    let inside = Rect::from_min_max(place.min + vec2(8.0, 3.0), place.max - vec2(8.0, 3.0));
    let edit = TextEdit::singleline(text).id(id).frame(Frame::NONE).margin(Margin::ZERO);
    let edit = edit.font(FontId::proportional(phone::grown(ui.ctx()).1)).text_color(theme.foreground);
    let hint = RichText::new(hint).size(phone::grown(ui.ctx()).1).color(theme.suggestion);
    let field = ui.place(inside, edit.hint_text(hint).desired_width(inside.width()).align(Align2::LEFT_CENTER));
    field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) && !text.trim().is_empty()
}
