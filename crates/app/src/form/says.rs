//! What a page only says: a value, a paragraph, a remark.

use super::{Form, PAD, stay};
use crate::theme::{Face, TEXT_BODY, TEXT_META, Theme};
use egui::{Color32, Pos2, Rect, Role, Sense, WidgetInfo, pos2, vec2};

impl Form<'_> {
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
        stay::mark(self.ui, ("note", text.text()), rect.top());
        let said = self.ui.interact(rect, self.ui.scope_id().with(("note", text.text())), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.text()));
        self.ui.painter().galley(rect.left_center() - vec2(0.0, text.size().y / 2.0), text, ink);
    }

    /// A few words that go on with what is above them.
    pub fn remark(&mut self, text: &str, ink: Color32) {
        let text = self.view.set.text(text, Theme::text(Face::Text, TEXT_META, ink), self.wide());
        let rect = self.more(text.size().y + 10.0);
        self.read(rect.min, text, ink);
    }

    /// Words of a place of their own, which a person can have read to them.
    pub fn read(&self, at: Pos2, galley: std::sync::Arc<egui::Galley>, ink: Color32) {
        let id = self.ui.scope_id().with(("read", galley.text(), at.y as i32));
        let said = self.ui.interact(Rect::from_min_size(at, galley.size()), id, Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text()));
        self.ui.painter().galley(at, galley, ink);
    }
}
