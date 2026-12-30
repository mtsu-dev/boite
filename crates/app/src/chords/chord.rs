//! One press: a key, and what is held with it. How the file writes it, how a person reads it, and what is heard of it.

use egui::{Event, Key, Modifiers};

/// What the key is called that is held for most of them.
const COMMAND: &str = if MAC { "Cmd" } else { "Ctrl" };
const MAC: bool = cfg!(target_os = "macos");

/// A sentence that names Ctrl, as a person reads it on this keyboard.
pub fn here(text: &str) -> String {
    let text = text.replace("Ctrl", COMMAND);
    if MAC { text.replace(" Win ", " Ctrl ").replace(" Win,", " Ctrl,") } else { text }
}

/// The keys that the file names otherwise than egui does.
const NAMES: [(&str, Key); 16] = [
    ("up", Key::ArrowUp),
    ("down", Key::ArrowDown),
    ("left", Key::ArrowLeft),
    ("right", Key::ArrowRight),
    ("equal", Key::Equals),
    ("backquote", Key::Backtick),
    ("bracketleft", Key::OpenBracket),
    ("bracketright", Key::CloseBracket),
    (":", Key::Colon),
    ("|", Key::Pipe),
    ("?", Key::Questionmark),
    ("!", Key::Exclamationmark),
    ("{", Key::OpenCurlyBracket),
    ("}", Key::CloseCurlyBracket),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
];

/// What the file calls the wheel of the mouse.
const WHEEL: &str = "wheel";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    modifiers: Modifiers,
    part: Part,
}

/// What is pressed, or turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Key(Key),
    Wheel,
}

/// Those that a chord tells apart: the same one is Ctrl on a keyboard and Cmd on that of a Mac.
pub fn own(held: Modifiers) -> Modifiers {
    Modifiers { command: held.command, alt: held.alt, shift: held.shift, ..Modifiers::NONE }
}

impl Chord {
    /// `mod+shift+k`.
    pub fn parse(text: &str) -> Option<Self> {
        // `mod++` ends with the plus key.
        let text = text.trim();
        let text = text.strip_suffix("++").map_or_else(|| text.to_string(), |held| format!("{held}+plus"));
        let mut parts: Vec<_> = text.split('+').map(str::trim).collect();
        let name = parts.pop()?;
        let mut modifiers = Modifiers::NONE;
        for part in parts {
            match part {
                "mod" => modifiers.command = true,
                // The same one is Ctrl on a keyboard and Cmd on that of a Mac. The other one is not heard here.
                "ctrl" | "control" if !MAC => modifiers.command = true,
                "meta" | "cmd" | "command" | "win" if MAC => modifiers.command = true,
                "alt" | "option" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                _ => return None,
            }
        }
        if name == WHEEL {
            return Some(Self::wheel(modifiers));
        }
        let known = NAMES.iter().find(|(known, _)| *known == name).map(|(_, key)| *key);
        let mut letters = name.chars();
        let name: String = letters.next()?.to_uppercase().chain(letters).collect();
        Some(Self { modifiers, part: Part::Key(known.or_else(|| Key::from_name(&name))?) })
    }

    /// The wheel, while these are held.
    pub fn wheel(held: Modifiers) -> Self {
        Self { modifiers: own(held), part: Part::Wheel }
    }

    /// What is held for the wheel, if it is about that.
    pub fn turned(self) -> Option<Modifiers> {
        (self.part == Part::Wheel).then_some(self.modifiers)
    }

    fn key(self) -> Option<Key> {
        match self.part {
            Part::Key(key) => Some(key),
            Part::Wheel => None,
        }
    }

    /// As the file has it, for a key that it has a name for.
    pub fn written(self) -> Option<String> {
        let held = [(self.modifiers.command, "mod"), (self.modifiers.alt, "alt"), (self.modifiers.shift, "shift")];
        let held = held.into_iter().filter(|(is, _)| *is).map(|(_, name)| name);
        let key = self.key().map_or_else(
            || WHEEL.into(),
            |key| {
                let named = NAMES.iter().find(|(_, named)| *named == key).map(|(name, _)| (*name).to_string());
                named.unwrap_or_else(|| key.name().to_lowercase())
            },
        );
        let text = held.map(String::from).chain([key]).collect::<Vec<_>>().join("+");
        (Self::parse(&text) == Some(self)).then_some(text)
    }

    /// The keys that an event tells of. The system says a copy, a cut or a paste in the place of its keys.
    pub fn heard(event: &Event, held: Modifiers) -> Option<Self> {
        let (key, held) = match event {
            // Many keyboards write a digit with Shift only: with Alt, the digit that is on the key counts.
            Event::Key { physical_key: Some(key), pressed: true, modifiers, .. }
                if (Key::Num0..=Key::Num9).contains(key) && modifiers.alt && !modifiers.command =>
            {
                (*key, *modifiers)
            }
            Event::Key { key, pressed: true, modifiers, .. } => (*key, *modifiers),
            Event::Copy => (Key::C, held),
            Event::Cut => (Key::X, held),
            Event::Paste(_) => (Key::V, held),
            _ => return None,
        };
        let command = held.command || !matches!(event, Event::Key { .. });
        Some(Self { modifiers: Modifiers { command, ..own(held) }, part: Part::Key(key) })
    }

    /// The same for one that does something: a plain copy, cut or paste stays what it is.
    pub fn of(event: &Event, held: Modifiers) -> Option<Self> {
        let is_plain = matches!(event, Event::Copy | Event::Cut) && !held.shift && !held.alt;
        Self::heard(event, held).filter(|_| !is_plain && !matches!(event, Event::Paste(_)))
    }

    /// Without one of these held, a key is typing.
    pub fn is_free(self) -> bool {
        let name = self.key().map_or("", Key::name);
        let number = name.strip_prefix('F').is_some_and(|number| number.parse::<u8>().is_ok());
        self.modifiers.command || self.modifiers.alt || number
    }

    /// Escape on its own, which takes back what was begun.
    pub fn is_escape(self) -> bool {
        self.key() == Some(Key::Escape) && self.modifiers == Modifiers::NONE
    }

    /// A letter with Ctrl alone, or one of the few signs that a terminal sends as such, is for the program that runs in
    /// it. With Shift or Alt it means nothing there.
    pub fn is_of_a_program(self) -> bool {
        const SIGNS: [Key; 4] = [Key::OpenBracket, Key::CloseBracket, Key::Backslash, Key::Space];
        let Some(key) = self.key() else { return false };
        let is_letter = matches!(key.name().as_bytes(), [b'A'..=b'Z']);
        self.modifiers == Modifiers::COMMAND && !MAC && (is_letter || SIGNS.contains(&key))
    }

    /// Whether the window keeps it for itself, to end or to change its size.
    pub fn reserved(self) -> Option<Reserved> {
        let held = self.modifiers;
        match self.key()? {
            _ if !held.command || held.alt => None,
            Key::Q if !held.shift => Some(Reserved::Quit),
            Key::Equals | Key::Plus | Key::Minus | Key::Num0 => Some(Reserved::Zoom),
            _ => None,
        }
    }

    /// The name of each key, as it is written on it.
    pub fn parts(self, french: bool) -> Vec<&'static str> {
        let mut parts = held(self.modifiers, french);
        let Some(key) = self.key() else {
            parts.push(if french { "Molette" } else { "Wheel" });
            return parts;
        };
        parts.push(match key {
            Key::ArrowUp => "\u{2191}",
            Key::ArrowDown => "\u{2193}",
            Key::ArrowLeft => "\u{2190}",
            Key::ArrowRight => "\u{2192}",
            Key::Enter if french => "Entrée",
            Key::Escape if french => "Échap",
            Key::Space if french => "Espace",
            key => key.symbol_or_name(),
        });
        parts
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reserved {
    Quit,
    Zoom,
}

/// The names of the keys that are held.
pub fn held(modifiers: Modifiers, french: bool) -> Vec<&'static str> {
    let shift = if french { "Maj" } else { "Shift" };
    let all = [(modifiers.command, COMMAND), (modifiers.alt, "Alt"), (modifiers.shift, shift)];
    all.into_iter().filter(|(is, _)| *is).map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_heard_is_written_as_the_file_reads_it() {
        for text in [
            "mod+shift+k",
            "alt+up",
            "f2",
            "mod+pagedown",
            "mod+plus",
            "mod+comma",
            "alt+?",
            "mod+bracketleft",
            "alt+shift+wheel",
        ] {
            let chord = Chord::parse(text).unwrap_or_else(|| panic!("{text} is not read"));
            assert_eq!(chord.written().as_deref(), Some(text));
        }
        for unknown in ["", "mod+", "mod+é", "k+mod", if MAC { "ctrl+k" } else { "cmd+k" }] {
            assert_eq!(Chord::parse(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn a_digit_is_the_one_on_its_key() {
        let press = |key, physical_key, modifiers| {
            let event = Event::Key { key, physical_key: Some(physical_key), pressed: true, repeat: false, modifiers };
            Chord::of(&event, modifiers)
        };
        // The key of the 4 writes an apostrophe on a French keyboard, and that of the 6 a dash.
        assert_eq!(press(Key::Quote, Key::Num4, Modifiers::ALT), Chord::parse("alt+4"));
        assert_eq!(press(Key::Minus, Key::Num6, Modifiers::ALT), Chord::parse("alt+6"));
        assert_eq!(press(Key::Minus, Key::Num6, Modifiers::COMMAND), Chord::parse("mod+minus"));
    }

    #[test]
    fn a_key_alone_is_typing_and_two_are_of_the_window() {
        let free = |text| Chord::parse(text).is_some_and(Chord::is_free);
        assert!(free("mod+k") && free("alt+shift+up") && free("f5"));
        assert!(!free("k") && !free("shift+k") && !free("shift+wheel"));
        let reserved = |text| Chord::parse(text).and_then(Chord::reserved);
        assert_eq!(reserved("mod+q"), Some(Reserved::Quit));
        assert_eq!(reserved("mod+shift+plus"), Some(Reserved::Zoom));
        assert_eq!(reserved("mod+alt+q"), None);
    }
}
