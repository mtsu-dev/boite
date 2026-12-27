//! The keys and the pointers of egui, as X and CSS call them.

use egui::{CursorIcon, Key, Modifiers, PointerButton};

/// Where each key is on a keyboard, and what it is without a letter of its own. A place is 0 when it has none here, and
/// so is a name.
#[rustfmt::skip]
const KEYS: [(Key, u16, u32); 92] = [
    (Key::Escape, 9, 0xff1b), (Key::Backspace, 22, 0xff08), (Key::Tab, 23, 0xff09), (Key::Enter, 36, 0xff0d),
    (Key::Space, 65, 0x20), (Key::Insert, 118, 0xff63), (Key::Delete, 119, 0xffff), (Key::Home, 110, 0xff50),
    (Key::End, 115, 0xff57), (Key::PageUp, 112, 0xff55), (Key::PageDown, 117, 0xff56), (Key::ArrowLeft, 113, 0xff51),
    (Key::ArrowUp, 111, 0xff52), (Key::ArrowRight, 114, 0xff53), (Key::ArrowDown, 116, 0xff54),
    (Key::Num1, 10, 0x31), (Key::Num2, 11, 0x32), (Key::Num3, 12, 0x33), (Key::Num4, 13, 0x34), (Key::Num5, 14, 0x35),
    (Key::Num6, 15, 0x36), (Key::Num7, 16, 0x37), (Key::Num8, 17, 0x38), (Key::Num9, 18, 0x39), (Key::Num0, 19, 0x30),
    (Key::Minus, 20, 0x2d), (Key::Equals, 21, 0x3d), (Key::OpenBracket, 34, 0x5b), (Key::CloseBracket, 35, 0x5d),
    (Key::Semicolon, 47, 0x3b), (Key::Quote, 48, 0x27), (Key::Backtick, 49, 0x60), (Key::Backslash, 51, 0x5c),
    (Key::Comma, 59, 0x2c), (Key::Period, 60, 0x2e), (Key::Slash, 61, 0x2f), (Key::IntlBackslash, 94, 0x3c),
    (Key::Colon, 0, 0x3a), (Key::Pipe, 0, 0x7c), (Key::Questionmark, 0, 0x3f), (Key::Exclamationmark, 0, 0x21),
    (Key::OpenCurlyBracket, 0, 0x7b), (Key::CloseCurlyBracket, 0, 0x7d), (Key::Plus, 0, 0x2b),
    (Key::Q, 24, 0x71), (Key::W, 25, 0x77), (Key::E, 26, 0x65), (Key::R, 27, 0x72), (Key::T, 28, 0x74),
    (Key::Y, 29, 0x79), (Key::U, 30, 0x75), (Key::I, 31, 0x69), (Key::O, 32, 0x6f), (Key::P, 33, 0x70),
    (Key::A, 38, 0x61), (Key::S, 39, 0x73), (Key::D, 40, 0x64), (Key::F, 41, 0x66), (Key::G, 42, 0x67),
    (Key::H, 43, 0x68), (Key::J, 44, 0x6a), (Key::K, 45, 0x6b), (Key::L, 46, 0x6c), (Key::Z, 52, 0x7a),
    (Key::X, 53, 0x78), (Key::C, 54, 0x63), (Key::V, 55, 0x76), (Key::B, 56, 0x62), (Key::N, 57, 0x6e),
    (Key::M, 58, 0x6d),
    (Key::F1, 67, 0xffbe), (Key::F2, 68, 0xffbf), (Key::F3, 69, 0xffc0), (Key::F4, 70, 0xffc1), (Key::F5, 71, 0xffc2),
    (Key::F6, 72, 0xffc3), (Key::F7, 73, 0xffc4), (Key::F8, 74, 0xffc5), (Key::F9, 75, 0xffc6), (Key::F10, 76, 0xffc7),
    (Key::F11, 95, 0xffc8), (Key::F12, 96, 0xffc9),
    (Key::ShiftLeft, 50, 0xffe1), (Key::ShiftRight, 62, 0xffe2), (Key::ControlLeft, 37, 0xffe3),
    (Key::ControlRight, 105, 0xffe4), (Key::AltLeft, 64, 0xffe9), (Key::AltRight, 108, 0xffea),
    (Key::SuperLeft, 133, 0xffeb), (Key::SuperRight, 134, 0xffec), (Key::CapsLock, 66, 0xffe5),
    (Key::Menu, 135, 0xff67),
];

/// Where a key is, by itself or by the one that is in its place on a keyboard of the United States.
pub fn place(key: Key, physical: Option<Key>) -> u16 {
    let at = |key| KEYS.iter().find(|(one, ..)| *one == key).map_or(0, |(_, place, _)| *place);
    match at(physical.unwrap_or(key)) {
        0 => at(key),
        place => place,
    }
}

/// What a key without a letter of its own is called, and one that is held with others.
pub fn name(key: Key, held: Modifiers) -> Option<u32> {
    let name = KEYS.iter().find(|(one, ..)| *one == key)?.2;
    Some(match name {
        // Tab the other way has a name of its own.
        0xff09 if held.shift => 0xfe20,
        0x61..=0x7a if held.shift => name - 0x20,
        _ => name,
    })
}

/// What a letter is called.
pub fn letter(letter: char) -> u32 {
    match u32::from(letter) {
        latin @ (0x20..=0x7e | 0xa0..=0xff) => latin,
        other => 0x0100_0000 | other,
    }
}

/// What is held, as X counts it.
pub const fn held(keys: Modifiers) -> u32 {
    (keys.shift as u32) | (keys.ctrl as u32) << 2 | (keys.alt as u32) << 3
}

/// The number of a button, and what it is among those that are held.
pub const fn button(button: PointerButton) -> (u32, u32) {
    match button {
        PointerButton::Primary => (1, 1 << 8),
        PointerButton::Middle => (2, 1 << 9),
        PointerButton::Secondary => (3, 1 << 10),
        PointerButton::Extra1 => (8, 0),
        PointerButton::Extra2 => (9, 0),
    }
}

/// The pointer that CSS calls so.
pub fn pointer(name: &str) -> CursorIcon {
    match name {
        "none" => CursorIcon::None,
        "pointer" => CursorIcon::PointingHand,
        "text" => CursorIcon::Text,
        "vertical-text" => CursorIcon::VerticalText,
        "wait" => CursorIcon::Wait,
        "progress" => CursorIcon::Progress,
        "help" => CursorIcon::Help,
        "context-menu" => CursorIcon::ContextMenu,
        "cell" => CursorIcon::Cell,
        "crosshair" => CursorIcon::Crosshair,
        "alias" => CursorIcon::Alias,
        "copy" => CursorIcon::Copy,
        "move" => CursorIcon::Move,
        "no-drop" => CursorIcon::NoDrop,
        "not-allowed" => CursorIcon::NotAllowed,
        "grab" => CursorIcon::Grab,
        "grabbing" => CursorIcon::Grabbing,
        "all-scroll" => CursorIcon::AllScroll,
        "zoom-in" => CursorIcon::ZoomIn,
        "zoom-out" => CursorIcon::ZoomOut,
        "col-resize" => CursorIcon::ResizeColumn,
        "row-resize" => CursorIcon::ResizeRow,
        "n-resize" => CursorIcon::ResizeNorth,
        "e-resize" => CursorIcon::ResizeEast,
        "s-resize" => CursorIcon::ResizeSouth,
        "w-resize" => CursorIcon::ResizeWest,
        "ne-resize" => CursorIcon::ResizeNorthEast,
        "nw-resize" => CursorIcon::ResizeNorthWest,
        "se-resize" => CursorIcon::ResizeSouthEast,
        "sw-resize" => CursorIcon::ResizeSouthWest,
        "ew-resize" => CursorIcon::ResizeHorizontal,
        "ns-resize" => CursorIcon::ResizeVertical,
        "nesw-resize" => CursorIcon::ResizeNeSw,
        "nwse-resize" => CursorIcon::ResizeNwSe,
        _ => CursorIcon::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_is_called_as_x_does() {
        assert_eq!([letter('a'), letter('é'), letter('€'), letter('日')], [0x61, 0xe9, 0x0100_20ac, 0x0100_65e5]);
        assert_eq!(name(Key::Tab, Modifiers::SHIFT), Some(0xfe20));
        assert_eq!(name(Key::A, Modifiers::CTRL), Some(0x61));
        assert_eq!(place(Key::A, Some(Key::Q)), 24, "a French keyboard");
        assert_eq!(held(Modifiers::CTRL | Modifiers::SHIFT), 5);
    }
}
