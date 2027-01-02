//! The keys of a person who has the keyboard of a screen: all of them go there, those of the window too.

use super::hand::is_on_screen;
use egui::{Context, Event, Key, Plugin, RawInput};
use std::mem;

/// What the keyboard did since the last frame, taken before anything else of the window reads it: a game has a use for
/// Ctrl with W, and the window would close a tab.
#[derive(Default)]
pub struct Keys(Vec<Event>);

impl Keys {
    /// Comes before the others that read the keys.
    pub fn install(ctx: &Context) {
        ctx.add_plugin(Self::default());
    }

    pub(super) fn taken(ctx: &Context) -> Vec<Event> {
        ctx.with_plugin(|keys: &mut Self| mem::take(&mut keys.0)).unwrap_or_default()
    }
}

impl Plugin for Keys {
    fn debug_name(&self) -> &'static str {
        "keys of a screen"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.0.clear();
        if is_on_screen(ctx) {
            self.0 = input.events.extract_if(.., |event| is_key(event)).collect();
        }
    }
}

const fn is_key(event: &Event) -> bool {
    use Event::{Copy, Cut, Ime, Paste, PasteImage, Text};
    matches!(event, Event::Key { .. } | Text(_) | Copy | Cut | Paste(_) | PasteImage(_) | Ime(_))
}

const NAMES: [(Key, &str); 36] = [
    (Key::Escape, "Escape"),
    (Key::Tab, "Tab"),
    (Key::Enter, "Return"),
    (Key::Space, "space"),
    (Key::Backspace, "BackSpace"),
    (Key::Delete, "Delete"),
    (Key::Insert, "Insert"),
    (Key::Home, "Home"),
    (Key::End, "End"),
    (Key::PageUp, "Page_Up"),
    (Key::PageDown, "Page_Down"),
    (Key::ArrowLeft, "Left"),
    (Key::ArrowRight, "Right"),
    (Key::ArrowUp, "Up"),
    (Key::ArrowDown, "Down"),
    (Key::ShiftLeft, "Shift_L"),
    (Key::ShiftRight, "Shift_R"),
    (Key::ControlLeft, "Control_L"),
    (Key::ControlRight, "Control_R"),
    (Key::AltLeft, "Alt_L"),
    (Key::AltRight, "Alt_R"),
    (Key::SuperLeft, "Super_L"),
    (Key::SuperRight, "Super_R"),
    (Key::Menu, "Menu"),
    (Key::Minus, "minus"),
    (Key::Equals, "equal"),
    (Key::OpenBracket, "bracketleft"),
    (Key::CloseBracket, "bracketright"),
    (Key::Backslash, "backslash"),
    (Key::IntlBackslash, "less"),
    (Key::Semicolon, "semicolon"),
    (Key::Quote, "apostrophe"),
    (Key::Backtick, "grave"),
    (Key::Comma, "comma"),
    (Key::Period, "period"),
    (Key::Slash, "slash"),
];

/// The name of a key in X11. By its place on a keyboard, when that is known, as it reads on one of the United States: a
/// game's W, A, S and D stay under the same fingers. The locks have none, which would stay on over there.
pub fn name(key: Key, place: Option<Key>) -> Option<String> {
    let key = place.unwrap_or(key);
    if let Some((_, name)) = NAMES.iter().find(|(one, _)| *one == key) {
        return Some((*name).into());
    }
    let is_plain = (Key::Num0..=Key::Num9).contains(&key) || (Key::A..=Key::Z).contains(&key);
    (is_plain || (Key::F1..=Key::F24).contains(&key)).then(|| match key.name() {
        letter if is_plain => letter.to_lowercase(),
        other => other.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_named_by_its_place() {
        let said = |key, place| name(key, place);
        assert_eq!(said(Key::Z, Some(Key::W)).as_deref(), Some("w"), "the one that goes forward in France");
        for (key, x11) in [(Key::A, "a"), (Key::Num7, "7"), (Key::F12, "F12"), (Key::Space, "space")] {
            assert_eq!(said(key, None).as_deref(), Some(x11));
        }
        assert_eq!(said(Key::ShiftRight, Some(Key::ShiftRight)).as_deref(), Some("Shift_R"));
        assert_eq!((said(Key::CapsLock, None), said(Key::Colon, None)), (None, None));
    }
}
