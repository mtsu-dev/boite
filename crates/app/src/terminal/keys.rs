//! What a program in a terminal reads for a key, a click or a paste.

use alacritty_terminal::term::TermMode;
use egui::{Key, Modifiers};

/// What a key sends, unless it writes: a letter comes as text.
pub fn bytes(key: Key, with: Modifiers, mode: TermMode) -> Option<String> {
    let bits = 1 + u8::from(with.shift) + 2 * u8::from(with.alt) + 4 * u8::from(with.ctrl);
    let alt = if with.alt { "\x1b" } else { "" };
    let letter = |last: char| match bits {
        1 if mode.contains(TermMode::APP_CURSOR) => format!("\x1bO{last}"),
        1 => format!("\x1b[{last}"),
        _ => format!("\x1b[1;{bits}{last}"),
    };
    let first = |last: char| {
        if bits == 1 { format!("\x1bO{last}") } else { format!("\x1b[1;{bits}{last}") }
    };
    let number = |code: u8| {
        if bits == 1 { format!("\x1b[{code}~") } else { format!("\x1b[{code};{bits}~") }
    };
    Some(match key {
        Key::Enter => format!("{alt}\r"),
        Key::Tab if with.shift => "\x1b[Z".into(),
        Key::Tab => format!("{alt}\t"),
        Key::Backspace if with.ctrl => "\x17".into(),
        Key::Backspace => format!("{alt}\x7f"),
        Key::Escape => format!("{alt}\x1b"),
        Key::ArrowUp => letter('A'),
        Key::ArrowDown => letter('B'),
        Key::ArrowRight => letter('C'),
        Key::ArrowLeft => letter('D'),
        Key::End => letter('F'),
        Key::Home => letter('H'),
        Key::Insert => number(2),
        Key::Delete => number(3),
        Key::PageUp => number(5),
        Key::PageDown => number(6),
        Key::F1 => first('P'),
        Key::F2 => first('Q'),
        Key::F3 => first('R'),
        Key::F4 => first('S'),
        Key::F5 => number(15),
        Key::F6 | Key::F7 | Key::F8 | Key::F9 | Key::F10 => number(17 + (key as u8 - Key::F6 as u8)),
        Key::F11 => number(23),
        Key::F12 => number(24),
        // Windows says AltGr as these two, and the sign it writes comes as text.
        _ if with.ctrl && !(cfg!(windows) && with.alt) => format!("{alt}{}", control(key)?),
        _ => return None,
    })
}

/// A letter or a sign with Ctrl.
fn control(key: Key) -> Option<char> {
    Some(match key {
        Key::Space | Key::Num2 => '\0',
        Key::OpenBracket => '\x1b',
        Key::Backslash => '\x1c',
        Key::CloseBracket => '\x1d',
        Key::Num6 => '\x1e',
        Key::Minus | Key::Slash => '\x1f',
        _ => match *key.symbol_or_name().as_bytes() {
            [letter @ b'A'..=b'Z'] => char::from(letter & 0x1f),
            _ => return None,
        },
    })
}

/// What was copied, as if it was typed. A program that asks for it is told where it begins and ends, which the text
/// itself can not say.
pub fn paste(text: &str, mode: TermMode) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r").replace('\x1b', "");
    if mode.contains(TermMode::BRACKETED_PASTE) { format!("\x1b[200~{text}\x1b[201~") } else { text }
}

/// What the pointer does, for a program that asks: `button` as the protocol counts them, with 32 for a motion.
pub fn mouse(mut button: u8, pressed: bool, with: Modifiers, mode: TermMode, at: (usize, usize)) -> Option<String> {
    button += 4 * u8::from(with.shift) + 8 * u8::from(with.alt) + 16 * u8::from(with.ctrl);
    let (column, line) = (at.0 + 1, at.1 + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        return Some(format!("\x1b[<{button};{column};{line}{}", if pressed { 'M' } else { 'm' }));
    }
    let button = if pressed { button } else { button | 3 };
    let sign = |value: usize| u8::try_from(value + 32).ok().filter(u8::is_ascii).map(char::from);
    Some(format!("\x1b[M{}{}{}", sign(button.into())?, sign(column)?, sign(line)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_says_what_a_program_reads() {
        const CTRL: Modifiers = Modifiers::CTRL;
        const ALT: Modifiers = Modifiers::ALT;
        const SHIFT: Modifiers = Modifiers::SHIFT;
        const NONE: Modifiers = Modifiers::NONE;
        let (plain, app) = (TermMode::empty(), TermMode::APP_CURSOR);
        let cases = [
            (Key::Enter, NONE, plain, "\r"),
            (Key::Escape, NONE, plain, "\x1b"),
            (Key::Tab, SHIFT, plain, "\x1b[Z"),
            (Key::Backspace, NONE, plain, "\x7f"),
            (Key::Backspace, CTRL, plain, "\x17"),
            (Key::Backspace, ALT, plain, "\x1b\x7f"),
            (Key::ArrowUp, NONE, plain, "\x1b[A"),
            (Key::ArrowUp, NONE, app, "\x1bOA"),
            (Key::ArrowLeft, CTRL, app, "\x1b[1;5D"),
            (Key::ArrowRight, ALT | SHIFT, plain, "\x1b[1;4C"),
            (Key::Home, NONE, plain, "\x1b[H"),
            (Key::Delete, NONE, plain, "\x1b[3~"),
            (Key::PageUp, SHIFT, plain, "\x1b[5;2~"),
            (Key::F1, NONE, plain, "\x1bOP"),
            (Key::F4, SHIFT, plain, "\x1b[1;2S"),
            (Key::F5, NONE, plain, "\x1b[15~"),
            (Key::F10, NONE, plain, "\x1b[21~"),
            (Key::F12, CTRL, plain, "\x1b[24;5~"),
            (Key::C, CTRL, plain, "\x03"),
            (Key::OpenBracket, CTRL, plain, "\x1b"),
            (Key::Space, CTRL, plain, "\0"),
        ];
        for (key, with, mode, read) in cases {
            assert_eq!(bytes(key, with, mode).as_deref(), Some(read), "{key:?} {with:?}");
        }
        let sign = if cfg!(windows) { None } else { Some("\x1b\x1a") };
        assert_eq!(bytes(Key::Z, CTRL | ALT, plain).as_deref(), sign, "Windows says AltGr so");
        assert_eq!(bytes(Key::A, NONE, plain), None, "a letter comes as text");
        assert_eq!(bytes(Key::A, ALT, plain), None);
    }

    #[test]
    fn a_paste_can_not_end_itself() {
        assert_eq!(paste("a\r\nb\n", TermMode::empty()), "a\rb\r");
        assert_eq!(paste("a\x1b[201~b", TermMode::BRACKETED_PASTE), "\x1b[200~a[201~b\x1b[201~");
    }

    #[test]
    fn the_pointer_says_where_it_is() {
        let (none, sgr) = (Modifiers::NONE, TermMode::SGR_MOUSE);
        assert_eq!(mouse(0, true, none, sgr, (0, 4)).as_deref(), Some("\x1b[<0;1;5M"));
        assert_eq!(mouse(2, false, Modifiers::CTRL, sgr, (99, 4)).as_deref(), Some("\x1b[<18;100;5m"));
        assert_eq!(mouse(64, true, none, TermMode::empty(), (1, 1)).as_deref(), Some("\x1b[M`\"\""));
        assert_eq!(mouse(0, false, none, TermMode::empty(), (1, 1)).as_deref(), Some("\x1b[M#\"\""));
        assert_eq!(mouse(0, true, none, TermMode::empty(), (150, 1)), None, "the old protocol does not count that far");
    }
}
