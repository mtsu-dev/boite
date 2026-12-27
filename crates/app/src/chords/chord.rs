//! One press: a key, and what is held with it. How the file writes it, how a person reads it, and what is heard of it.

use egui::{Event, Key, Modifiers};

/// What the key is called that is held for most of them.
const COMMAND: &str = if MAC { "Cmd" } else { "Ctrl" };
const MAC: bool = cfg!(target_os = "macos");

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    modifiers: Modifiers,
    key: Key,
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
        let known = NAMES.iter().find(|(known, _)| *known == name).map(|(_, key)| *key);
        let mut letters = name.chars();
        let name: String = letters.next()?.to_uppercase().chain(letters).collect();
        Some(Self { modifiers, key: known.or_else(|| Key::from_name(&name))? })
    }

    /// As the file has it, for a key that it has a name for.
    pub fn written(self) -> Option<String> {
        let held = [(self.modifiers.command, "mod"), (self.modifiers.alt, "alt"), (self.modifiers.shift, "shift")];
        let held = held.into_iter().filter(|(is, _)| *is).map(|(_, name)| name);
        let named = NAMES.iter().find(|(_, key)| *key == self.key).map(|(name, _)| (*name).to_string());
        let key = named.unwrap_or_else(|| self.key.name().to_lowercase());
        let text = held.map(String::from).chain([key]).collect::<Vec<_>>().join("+");
        (Self::parse(&text) == Some(self)).then_some(text)
    }

    /// The keys that an event tells of. The system says a copy, a cut or a paste in the place of its keys.
    pub fn heard(event: &Event, held: Modifiers) -> Option<Self> {
        let (key, held) = match event {
            Event::Key { key, pressed: true, modifiers, .. } => (*key, *modifiers),
            Event::Copy => (Key::C, held),
            Event::Cut => (Key::X, held),
            Event::Paste(_) => (Key::V, held),
            _ => return None,
        };
        let command = held.command || !matches!(event, Event::Key { .. });
        let modifiers = Modifiers { command, alt: held.alt, shift: held.shift, ..Modifiers::NONE };
        Some(Self { modifiers, key })
    }

    /// The same for one that does something: a plain copy, cut or paste stays what it is.
    pub fn of(event: &Event, held: Modifiers) -> Option<Self> {
        let is_plain = matches!(event, Event::Copy | Event::Cut) && !held.shift && !held.alt;
        Self::heard(event, held).filter(|_| !is_plain && !matches!(event, Event::Paste(_)))
    }

    /// Without one of these held, a key is typing.
    pub fn is_free(self) -> bool {
        let number = self.key.name().strip_prefix('F').is_some_and(|number| number.parse::<u8>().is_ok());
        self.modifiers.command || self.modifiers.alt || number
    }

    /// Escape on its own, which takes back what was begun.
    pub fn is_escape(self) -> bool {
        self.key == Key::Escape && self.modifiers == Modifiers::NONE
    }

    /// A letter with Ctrl alone, or anything with Alt alone, is for the program that runs in a terminal.
    pub fn is_of_a_program(self) -> bool {
        let held = self.modifiers;
        !held.shift && (held.command != held.alt) && (held.alt || self.key.name().len() == 1)
    }

    /// Whether the window keeps it for itself, to end or to change its size.
    pub fn reserved(self) -> Option<Reserved> {
        let held = self.modifiers;
        match self.key {
            _ if !held.command || held.alt => None,
            Key::Q if !held.shift => Some(Reserved::Quit),
            Key::Equals | Key::Plus | Key::Minus | Key::Num0 => Some(Reserved::Zoom),
            _ => None,
        }
    }

    /// The name of each key, as it is written on it.
    pub fn parts(self, french: bool) -> Vec<&'static str> {
        let mut parts = held(self.modifiers, french);
        parts.push(match self.key {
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
        for text in ["mod+shift+k", "alt+up", "f2", "mod+pagedown", "mod+plus", "mod+comma", "alt+?", "mod+bracketleft"]
        {
            let chord = Chord::parse(text).unwrap_or_else(|| panic!("{text} is not read"));
            assert_eq!(chord.written().as_deref(), Some(text));
        }
        for unknown in ["", "mod+", "mod+é", "k+mod", if MAC { "ctrl+k" } else { "cmd+k" }] {
            assert_eq!(Chord::parse(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn a_key_alone_is_typing_and_two_are_of_the_window() {
        let free = |text| Chord::parse(text).is_some_and(Chord::is_free);
        assert!(free("mod+k") && free("alt+shift+up") && free("f5"));
        assert!(!free("k") && !free("shift+k"));
        let reserved = |text| Chord::parse(text).and_then(Chord::reserved);
        assert_eq!(reserved("mod+q"), Some(Reserved::Quit));
        assert_eq!(reserved("mod+shift+plus"), Some(Reserved::Zoom));
        assert_eq!(reserved("mod+alt+q"), None);
    }
}
