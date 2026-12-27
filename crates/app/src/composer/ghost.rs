//! The next message its agent suggests: written in the empty box, for Tab to take and Escape to put away.

use super::{Composer, field::put_caret};
use crate::{
    app::{Shown, View},
    cut,
    sheet::Setter,
    store::{Conversation, Request},
    texts::Text,
    theme::{Face, RADIUS_SM, TEXT_META, Theme},
};
use egui::{Id, Key, Modifiers, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, vec2};

const SUGGESTED: Text = Text("Suggested next message", "Message suivant suggéré");
const TAB: &str = "Tab";

impl Composer {
    /// What is offered now, unless a key did something about it.
    pub(super) fn offered(&mut self, ui: &Ui, view: &View, asked: Option<&Request>) -> Option<String> {
        let open = view.store.open.as_ref().filter(|open| view.shown == Shown::Thread(open.thread))?;
        let offered = open.suggestion.as_ref().filter(|offered| !offered.text.trim().is_empty())?;
        let written = self.drafts.of(view.shown);
        let empty = written.text.is_empty() && written.files.is_empty() && written.is_free();
        let on = view.store.settings.get("promptSuggestions").and_then(|on| on.as_bool()) != Some(false);
        let free = empty && on && asked.is_none() && self.walk.is_none() && Conversation::running(open).is_none();
        if !free || self.unwanted.contains(&offered.turn_id) {
            return None;
        }
        if !super::field::is_here(ui) {
            return Some(offered.text.clone());
        }
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            self.unwanted.insert(offered.turn_id);
            return None;
        }
        if pressed(Key::Tab) {
            written.text.clone_from(&offered.text);
            written.typed(ui.input(|input| input.time));
            put_caret(ui.ctx(), written.text.chars().count());
            return None;
        }
        Some(offered.text.clone())
    }
}

/// Draws it where the first line is, with the key that takes it.
pub(super) fn show(ui: &Ui, set: &Setter, text: &str, place: Rect) {
    let theme = set.theme;
    let key = set.line(TAB, Theme::text(Face::Text, TEXT_META, theme.suggestion), f32::INFINITY);
    let badge = key.size() + vec2(10.0, 2.0);
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let said = set.line(line, super::field::reading(theme.suggestion), f32::INFINITY);
    let row = place.with_max_y(place.top() + said.size().y);
    let end = row.left() + said.size().x.min(row.width() - badge.x - 8.0);
    cut::line(ui, said, row.with_max_x(end));
    let badge = Rect::from_center_size(egui::pos2(end + 8.0 + badge.x / 2.0, row.center().y), badge);
    ui.painter().rect(
        badge,
        RADIUS_SM,
        theme.surface_2,
        Theme::hairline(theme.surface_2.blend(theme.border)),
        StrokeKind::Inside,
    );
    ui.painter().galley(badge.center() - key.size() / 2.0, key, theme.suggestion);
    let told = ui.interact(row, Id::unique("suggested message"), Sense::hover());
    let name = format!("{}: {text}", set.words.say(SUGGESTED));
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
}
