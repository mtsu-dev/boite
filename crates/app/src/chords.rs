//! The commands of the window, by the names of `keybindings.json`: what each is called, its keys, and those a person
//! chose in their place.

use crate::{texts::Text, theme::icon};
use api::keybindings::{self, Keybindings};
use egui::{Event, Key, Modifiers, Ui};

/// What the key is called that is held for most of them.
const COMMAND: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

pub struct Command {
    pub id: &'static str,
    pub name: Text,
    key: &'static str,
    pub mark: char,
    /// It is about the conversation on screen.
    pub here: bool,
}

/// Each on a line: its name, its keys, its icon, what it is called, and whether it is about the conversation on screen.
macro_rules! commands {
    ($($id:literal $key:literal $mark:ident $english:literal $french:literal $here:literal;)*) => {
        pub const ALL: &[Command] = &[$(Command {
            id: $id, name: Text($english, $french), key: $key, mark: icon::$mark, here: $here,
        }),*];
    };
}

commands! {
    "new-thread" "mod+n" PLUS "New conversation" "Nouvelle conversation" false;
    "palette" "mod+k" SEARCH "Search" "Rechercher" false;
    "add-project" "" FOLDER_PLUS "Add a project" "Ajouter un projet" false;
    "sidebar" "mod+s" PANEL_CLOSE "Show or hide the sidebar" "Afficher ou masquer la barre latérale" false;
    "settings" "mod+comma" GEAR "Open settings" "Ouvrir les réglages" false;
    "appearance" "" PALETTE "Appearance settings" "Réglages d'apparence" false;
    "providers" "" PLUG "Providers and accounts" "Fournisseurs et comptes" false;
    "theme-dark" "" PALETTE "Dark theme" "Thème sombre" false;
    "theme-light" "" PALETTE "Light theme" "Thème clair" false;
    "theme-system" "" PALETTE "System theme" "Thème du système" false;
    "panel" "mod+alt+b" SIDE_OPEN "Show or hide the panel" "Afficher ou masquer le panneau" true;
    "changes" "mod+shift+c" DIFF "Changes" "Modifications" true;
    "files" "mod+shift+f" FOLDER "Files" "Fichiers" true;
    "browser" "mod+shift+j" GLOBE "Browser" "Navigateur" true;
    "tasks" "mod+shift+k" LIST_CHECKS "Goal and tasks" "Objectif et tâches" true;
    "trace" "" CPU "Processes" "Processus" true;
    "terminal" "mod+j" TERMINAL "Show or hide the terminal" "Afficher ou masquer le terminal" true;
    "close-surface" "mod+w" CLOSE "Close the active surface" "Fermer la surface active" true;
    "pin" "" PIN "Pin or unpin this conversation" "Épingler ou désépingler cette conversation" true;
    "find" "mod+f" SEARCH "Find in this conversation" "Chercher dans cette conversation" true;
    "rename" "f2" PENCIL "Rename this conversation" "Renommer cette conversation" true;
    "retitle" "" PENCIL "Have the agent rename it" "Renommer avec l'agent" true;
    "archive" "" ARCHIVE "Archive this conversation" "Archiver cette conversation" true;
    "copy-answer" "mod+alt+c" COPY "Copy the last answer" "Copier la dernière réponse" true;
    "reopen-thread" "mod+shift+t" AGAIN "Reopen the conversation archived last" "Rouvrir la dernière conversation archivée" false;
    "send-and-draft" "mod+enter" ARROW_UP "Send, then begin another conversation" "Envoyer, puis commencer une autre conversation" false;
    "stash" "mod+shift+s" INBOX "Put the message aside, or take it back" "Mettre le message de côté, ou le reprendre" false;
    "composer-model" "mod+shift+m" SPARKLES "Choose the model" "Choisir le modèle" false;
    "composer-effort" "" ZAP "Choose the effort" "Choisir l'effort" false;
    "composer-mode" "" HAND "Choose the permissions" "Choisir les permissions" false;
    "composer-attach" "" PAPERCLIP "Attach files" "Joindre des fichiers" false;
    "focus-composer" "mod+l" PENCIL "Go to the message box" "Aller au champ de message" false;
    "thread-previous" "alt+up" ARROW_UP "Previous conversation" "Conversation précédente" false;
    "thread-next" "alt+down" ARROW_DOWN "Next conversation" "Conversation suivante" false;
    "waiting-previous" "alt+shift+up" ARROW_UP "Previous conversation that needs you" "Conversation précédente qui vous attend" false;
    "waiting-next" "alt+shift+down" ARROW_DOWN "Next conversation that needs you" "Conversation suivante qui vous attend" false;
    "project-previous" "mod+alt+pageup" ARROW_UP "Previous project" "Projet précédent" false;
    "project-next" "mod+alt+pagedown" ARROW_DOWN "Next project" "Projet suivant" false;
    "thread-1" "alt+1" ARROW_RIGHT "First conversation of the list" "Première conversation de la liste" false;
}

/// They work in a terminal too, which has the other keys.
const EVERYWHERE: [&str; 6] = ["panel", "changes", "files", "browser", "tasks", "terminal"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chord {
    modifiers: Modifiers,
    key: Key,
}

/// The keys of each command, as they are now.
pub struct Chords(Vec<(String, Chord)>);

impl Default for Chords {
    fn default() -> Self {
        Self::of(None)
    }
}

impl Chords {
    /// Those of the window, with those a person chose.
    pub fn of(chosen: Option<&Keybindings>) -> Self {
        let digits = (2..10).map(|digit| (format!("thread-{digit}"), format!("alt+{digit}")));
        let all = ALL.iter().map(|command| (command.id.to_string(), command.key.to_string())).chain(digits);
        let mut chords = Vec::new();
        for (id, key) in all {
            let own = match chosen.and_then(|chosen| chosen.bindings.get(&id)) {
                None => vec![key],
                Some(None) => Vec::new(),
                Some(Some(keybindings::Keys::One(key))) => vec![key.clone()],
                Some(Some(keybindings::Keys::Several(keys))) => keys.iter().filter_map(outside).collect(),
            };
            chords.extend(own.iter().filter_map(|key| Some((id.clone(), Chord::parse(key)?))));
        }
        Self(chords)
    }

    /// How the first keys of a command are written.
    pub fn label(&self, id: &str, french: bool) -> Option<String> {
        self.0.iter().find(|(known, _)| known == id).map(|(_, chord)| chord.label(french))
    }

    /// The command whose keys were pressed. In a terminal, only a few are.
    pub fn pressed(&self, ui: &Ui, terminal: bool) -> Option<&str> {
        ui.input_mut(|input| {
            let held = input.modifiers;
            let taken = input.events.iter().enumerate().find_map(|(at, event)| {
                let chord = Chord::of(event, held)?;
                let known =
                    |(id, known): &&(String, Chord)| *known == chord && (!terminal || EVERYWHERE.contains(&&**id));
                Some((at, self.0.iter().find(known)?))
            });
            let (at, (id, _)) = taken?;
            input.events.remove(at);
            Some(&**id)
        })
    }
}

fn outside(key: &keybindings::Key) -> Option<String> {
    match key {
        keybindings::Key::Somewhere { when, .. } if when == "terminal" => None,
        keybindings::Key::Anywhere(key) | keybindings::Key::Somewhere { key, .. } => Some(key.clone()),
    }
}

impl Chord {
    /// `mod+shift+k`.
    fn parse(text: &str) -> Option<Self> {
        let mut parts: Vec<_> = text.split('+').collect();
        let name = parts.pop()?;
        let mut modifiers = Modifiers::NONE;
        for part in parts {
            match part {
                "mod" | "ctrl" | "cmd" => modifiers.command = true,
                "alt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                _ => return None,
            }
        }
        let name = match name {
            "up" | "down" | "left" | "right" => {
                format!("Arrow{}{}", name[..1].to_uppercase(), &name[1..])
            }
            "pageup" => "PageUp".into(),
            "pagedown" => "PageDown".into(),
            "equal" => "Equals".into(),
            "backquote" => "Backtick".into(),
            "bracketleft" => "OpenBracket".into(),
            "bracketright" => "CloseBracket".into(),
            "" => return None,
            name => format!("{}{}", name[..1].to_uppercase(), &name[1..]),
        };
        Some(Self { modifiers, key: Key::from_name(&name)? })
    }

    /// The keys that an event tells of. The system says a copy, a cut or a paste in the place of its keys.
    fn of(event: &Event, held: Modifiers) -> Option<Self> {
        let (key, held) = match event {
            Event::Key { key, pressed: true, modifiers, .. } => (*key, *modifiers),
            Event::Copy if held.shift || held.alt => (Key::C, held),
            Event::Cut if held.shift || held.alt => (Key::X, held),
            _ => return None,
        };
        let command = held.command || matches!(event, Event::Copy | Event::Cut);
        let modifiers = Modifiers { command, alt: held.alt, shift: held.shift, ..Modifiers::NONE };
        Some(Self { modifiers, key })
    }

    fn label(self, french: bool) -> String {
        let shift = if french { "Maj" } else { "Shift" };
        let held = [(self.modifiers.command, COMMAND), (self.modifiers.alt, "Alt"), (self.modifiers.shift, shift)];
        let held = held.into_iter().filter(|(is, _)| *is).map(|(_, name)| name);
        let key = match self.key {
            Key::ArrowUp => "\u{2191}",
            Key::ArrowDown => "\u{2193}",
            Key::ArrowLeft => "\u{2190}",
            Key::ArrowRight => "\u{2192}",
            Key::Enter if french => "Entrée",
            key => key.symbol_or_name(),
        };
        held.chain([key]).collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_person_moves_a_key_and_takes_one_away() {
        let chosen = |bindings| Keybindings { path: String::new(), bindings, errors: Vec::new() };
        let bindings = BTreeMap::from([
            ("sidebar".to_string(), Some(keybindings::Keys::One("mod+b".into()))),
            ("settings".to_string(), None),
        ]);
        let chords = Chords::of(Some(&chosen(bindings)));
        let label = |id| chords.label(id, true);
        assert_eq!(label("sidebar"), Some(format!("{COMMAND} B")));
        assert_eq!(label("settings"), None);
        assert_eq!(label("browser"), Some(format!("{COMMAND} Maj J")), "the others stay");
    }

    #[test]
    fn every_command_has_keys_that_are_read_and_no_two_the_same() {
        let written = ALL.iter().filter(|command| !command.key.is_empty()).count() + 8;
        let chords = Chords::default().0;
        assert_eq!(chords.len(), written);
        for (nth, (id, chord)) in chords.iter().enumerate() {
            let other = chords[..nth].iter().find(|(_, known)| known == chord);
            assert!(other.is_none(), "{id} has the keys of {other:?}");
        }
    }
}
