//! What a person writes in: a field at the end of a line or under its name, and what is in it until it is taken.

use super::{CONTROL, Form};
use crate::{
    app::late,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme},
};
use egui::{Frame, Id, Key, Margin, Rect, Role, StrokeKind, TextEdit, WidgetInfo, pos2, vec2};
use std::collections::HashMap;

/// What the name of a field needs beside it. With less, it goes over the field.
const NAMED: f32 = 240.0;

/// What is being written in the fields of a page, until it is taken.
pub type Written = HashMap<Id, String>;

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
    /// It has no ground of its own: it is on one already.
    pub bare: bool,
    /// Only Enter takes what is written, or a button that reads it with [`Form::held`]. Leaving the field keeps it there.
    pub stays: bool,
    /// Drawn before what is written.
    pub sign: Option<char>,
}

impl Default for Field<'_> {
    fn default() -> Self {
        Self { wide: 280.0, hint: "", unit: "", secret: false, tall: false, bare: false, stays: false, sign: None }
    }
}

/// A field for who does not see it: its name, and what is in it.
pub fn named(name: &str, text: &str) -> WidgetInfo {
    let mut info = WidgetInfo::text_edit(true, text, text, name);
    info.label = Some(name.into());
    info
}

impl Form<'_> {
    /// A field of several lines under its name.
    pub fn prose(&mut self, name: &str, about: &str, value: &str, hint: &str) -> Option<String> {
        self.under(name, about, value, Field { hint, tall: true, ..Field::default() })
    }

    /// A field as wide as the page, with its name over it.
    fn under(&mut self, name: &str, about: &str, value: &str, look: Field) -> Option<String> {
        self.line(name, about, 0.0);
        // It has room for all that is in it: what does not fit would go on over the lines under it.
        let tall = if look.tall { self.tall(self.held(name).unwrap_or(value), self.wide()).max(96.0) } else { CONTROL };
        let place = self.more(16.0 + tall);
        self.write(place.with_max_y(place.bottom() - 16.0), name, value, look)
    }

    /// How tall a field this wide is with this in it.
    pub fn tall(&self, text: &str, wide: f32) -> f32 {
        let font = Theme::text(Face::Text, TEXT_BODY, self.view.set.theme.foreground).font_id;
        let said = self.ui.painter().layout(text.into(), font, self.view.set.theme.foreground, wide - 24.0);
        said.size().y + 20.0
    }

    /// A field at the end of a line. Gives what was written once the person is done with it: by Enter, or by leaving
    /// but for one that [`Field::stays`].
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
        if held && look.secret {
            late::hides(self.ui.ctx(), id, false);
        }
        let mut text = self.written.get(&id).cloned().unwrap_or_else(|| value.into());
        let edge = if held { theme.composer_focus } else { theme.edge };
        if !look.bare {
            self.ui.painter().rect(
                place,
                RADIUS_MD,
                theme.surface_2,
                Theme::hairline(theme.surface_2.blend(edge)),
                StrokeKind::Inside,
            );
        }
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
        let inside = inside.with_min_x(inside.left() + if look.sign.is_some() { 22.0 } else { 0.0 });
        if let Some(sign) = look.sign {
            let sign = self.view.set.icon(sign, 15.0, theme.muted);
            let at = pos2(place.left() + 11.0, place.center().y - sign.size().y / 2.0);
            self.ui.painter().galley(at, sign, theme.muted);
        }
        let said = {
            let align = if look.tall { egui::Align2::LEFT_TOP } else { egui::Align2::LEFT_CENTER };
            // The page goes on under the line, not under the field.
            self.ui.place(inside, edit.desired_width(inside.width()).min_size(inside.size()).align(align))
        };
        said.widget_info(|| match look {
            Field { secret: true, .. } => WidgetInfo { role: Role::PasswordInput, ..named(name, "") },
            Field { tall: true, .. } => WidgetInfo { role: Role::MultilineTextInput, ..named(name, &text) },
            _ => named(name, &text),
        });
        if said.changed() {
            self.written.insert(id, text);
        }
        if !said.lost_focus() {
            return None;
        }
        let [enter, escape] = [Key::Enter, Key::Escape].map(|key| self.ui.input(|input| input.key_pressed(key)));
        let written = match look.stays && (look.tall || !escape) {
            // It is there until the core took it: what is refused can be written again. A long one is given up by its own
            // button, and not by Escape.
            true => self.written.get(&id).filter(|_| enter).cloned(),
            false => self.written.remove(&id),
        };
        written.filter(|text| !escape && text != value)
    }

    /// Empties a field: what was in it is taken, or given up.
    pub fn forget(&mut self, name: &str) {
        self.written.remove(&self.key(name));
    }

    /// Writes again in a field what was taken from it and refused.
    pub fn put_back(&mut self, name: &str, text: String) {
        self.written.insert(self.key(name), text);
    }

    /// What is being written in a field and not yet taken.
    pub fn held(&self, name: &str) -> Option<&str> {
        self.written.get(&self.key(name)).map(|text| &**text)
    }

    /// Whether a person is in a field, and a way to put them there.
    pub fn has(&self, name: &str) -> bool {
        self.ui.memory(|memory| memory.has_focus(self.key(name)))
    }

    pub fn take(&self, name: &str) {
        self.ui.memory_mut(|memory| memory.request_focus(self.key(name)));
    }

    /// Two parts of a page may have a field of the same name.
    pub(super) fn key(&self, name: &str) -> Id {
        self.ui.scope_id().with(("field", name))
    }
}
