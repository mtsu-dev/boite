//! What a phone puts over the box of a message: nothing, since its keyboard writes in the box itself (`keys.rs`).

pub use crate::browser::{is_touched, java::taps, page::back, says, typed as is_typed};
use crate::{
    app::{Seat, Shown},
    browser::{self, page},
};
use egui::{Color32, Context, Event, Rect, Ui, text::LayoutJob};

pub type Of = (Seat, Shown);

/// What was written over a box that is no more in view: nothing ever is.
pub struct Left {
    pub of: Of,
    pub had: String,
    pub written: String,
}

pub const fn left() -> Option<Left> {
    None
}

pub const fn taken() -> Option<Left> {
    None
}

pub const fn keys() -> Vec<Event> {
    Vec::new()
}

/// The box draws itself. The keyboard hears what it has, which the window may have changed since the last picture.
pub fn lay(
    _: &Ui,
    _: Rect,
    (_, text): (Of, &mut String),
    (_, offers): (Color32, bool),
    _: impl FnOnce(&str) -> LayoutJob,
) -> Option<bool> {
    browser::laid(text, offers);
    None
}

/// Ends a frame: the system hears what it left.
pub fn rest(ctx: &Context, around: Color32) {
    page::rest(ctx, around);
}
