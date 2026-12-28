//! The next message its agent suggests: written in the empty box, for Tab to take and Escape to put away. A finger has
//! no such keys: it finds it on a line over the text, which it presses, with a cross.

use super::{Composer, field::put_caret};
use crate::{
    app::{Shown, View},
    cut, menu, over, phone,
    sheet::{Look, Setter, press},
    store::{Conversation, Request},
    texts::Text,
    theme::{Face, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::TurnId;
use egui::{Context, Id, Key, Modifiers, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};

const SUGGESTED: Text = Text("Suggested next message", "Message suivant suggéré");
const USE: Text = Text("Use the suggested message: {}", "Utiliser le message suggéré\u{a0}: {}");
const DISMISS: Text = Text("Dismiss the suggestion", "Écarter la suggestion");
const TAB: &str = "Tab";
/// The line of a finger, and the air over it.
const CHIP: f32 = 44.0;
pub(super) const TALL: f32 = CHIP + 8.0;

/// Whether what is suggested has a line of its own.
pub(super) fn has_line(ctx: &Context) -> bool {
    phone::is_on(ctx) || over::is_touched()
}

impl Composer {
    /// What is offered now, and by which turn.
    pub(super) fn suggested(&mut self, view: &View, asked: Option<&Request>) -> Option<(TurnId, String)> {
        let open = view.store.open.as_ref().filter(|open| view.shown == Shown::Thread(open.thread))?;
        let offered = open.suggestion.as_ref().filter(|offered| !offered.text.trim().is_empty())?;
        let written = self.drafts.of(view.shown);
        let empty = written.text.is_empty() && written.files.is_empty() && written.is_free();
        let on = view.store.settings.get("promptSuggestions").and_then(|on| on.as_bool()) != Some(false);
        let free = empty && on && asked.is_none() && self.walk.is_none() && Conversation::running(open).is_none();
        (free && !self.unwanted.contains(&offered.turn_id)).then(|| (offered.turn_id, offered.text.clone()))
    }

    /// The same, unless a key did something about it.
    pub(super) fn offered(&mut self, ui: &Ui, view: &View, asked: Option<&Request>) -> Option<String> {
        let (turn, text) = self.suggested(view, asked)?;
        if !super::field::is_here(ui) {
            return Some(text);
        }
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            self.unwanted.insert(turn);
            return None;
        }
        if pressed(Key::Tab) {
            self.adopt(ui, view.shown, text);
            return None;
        }
        Some(text)
    }

    fn adopt(&mut self, ui: &Ui, shown: Shown, text: String) {
        let written = self.drafts.of(shown);
        put_caret(ui.ctx(), text.chars().count());
        written.text = text;
        written.typed(ui.input(|input| input.time));
    }

    /// Draws it on a line of its own at the top of this place, for a finger.
    pub(super) fn chip(&mut self, ui: &Ui, view: &View, (turn, text): (TurnId, String), place: Rect) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let place = place.shrink2(vec2(12.0, 0.0));
        let said = set.line(line, Theme::text(Face::Text, TEXT_META, theme.suggestion), place.width() - 12.0 - CHIP);
        let size = vec2(12.0 + said.size().x + CHIP, CHIP);
        let chip = Rect::from_min_size(pos2(place.left(), place.top() + 8.0), size);
        let edge = Theme::hairline(theme.surface_2.blend(theme.border));
        ui.painter().rect(chip, CHIP / 2.0, theme.surface_2, edge, StrokeKind::Inside);
        let id = Id::unique("suggested chip");
        let takes = chip.with_max_x(chip.right() - CHIP);
        let taken = press(ui, id, takes, &words.fill(USE, &text), Look::Drawn, theme).clicked();
        ui.painter().galley(pos2(chip.left() + 12.0, chip.center().y - said.size().y / 2.0), said, theme.suggestion);
        let cross = pos2(chip.right() - CHIP / 2.0, chip.center().y);
        if menu::small(ui, set, id.with("cross"), cross, icon::CLOSE, words.say(DISMISS)).clicked() {
            self.unwanted.insert(turn);
        } else if taken {
            self.adopt(ui, view.shown, text);
        }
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
    let badge = Rect::from_center_size(pos2(end + 8.0 + badge.x / 2.0, row.center().y), badge);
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
