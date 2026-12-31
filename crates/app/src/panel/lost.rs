//! What stands in the place of a page of ours that did not open or that ended, with a way to have it again.

use crate::{
    form::{CONTROL, button, button_wide},
    sheet::{Look, Setter},
    texts::{RETRY, Text},
    theme::{Face, TEXT_META, Theme},
    web,
};
use egui::{Rect, Role, Sense, Ui, WidgetInfo, vec2};

const NOT_HAD: Text = Text("The page could not be opened.", "La page n'a pas pu être ouverte.");

/// Says it there, and whether the person asks for the page once more.
pub fn show(ui: &Ui, set: &Setter, room: Rect) -> bool {
    let (draws, muted) = (web::draws(), set.theme.muted);
    let said = set.words.say(if draws { NOT_HAD } else { web::MISSING });
    let text = set.text(said, Theme::text(Face::Text, TEXT_META, muted), room.width() - 32.0);
    let place = Rect::from_min_size(room.min + vec2(16.0, 12.0), text.size());
    let held = ui.interact(place, ui.scope_id().with("no page"), Sense::hover());
    held.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    ui.painter().galley(place.min, text, muted);
    let again = set.words.say(RETRY);
    let place = Rect::from_min_size(place.left_bottom() + vec2(0.0, 12.0), vec2(button_wide(set, again), CONTROL));
    // Nothing draws one here before this program starts again.
    draws && button(ui, set, place, ("", again), Look::Outline)
}
