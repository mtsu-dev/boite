//! What a system writes with by itself over the box of a message. A program has none: it draws its own, which hears the
//! keys. `browser/over.rs` has that of a page.

use crate::app::{Seat, Shown};
use egui::{Color32, Rect, Ui, text::LayoutJob};

/// Whether it was laid over the box, which then only shows what is written.
pub fn lay(
    _: &Ui,
    _: Rect,
    _: ((Seat, Shown), &mut String),
    _: (Color32, bool),
    _: impl FnOnce(&str) -> LayoutJob,
) -> Option<bool> {
    None
}

/// Whether the person went back to the list from what was chosen in it, given whether that shows: what else than the
/// window has a button for it.
pub const fn back(_: &egui::Context, _: bool) -> bool {
    false
}

/// Says to the finger that rests that it has what it waited for.
pub const fn taps() {}

/// Whether a finger is what this is touched with. A desktop has room for all of it.
pub const fn is_touched() -> bool {
    false
}

/// Whether the keyboard of a phone takes a part of the screen.
pub const fn is_typed() -> bool {
    false
}

/// Takes it away unless it was laid in this frame, and gives what is around the window this colour.
pub const fn rest(_: &egui::Context, _: Color32) {}

/// The text of another field of several lines, which something else than its keys may have changed: only the keyboard of a phone has a copy of it.
pub const fn says(_: egui::Id, _: &str) {}
