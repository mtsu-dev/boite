//! The keys of each command: those of the window, with those a person chose in their place, and which of them would run
//! on one press.

use super::{ALL, Chord, SHELL};
use api::keybindings::{self, Key, Keybindings};
use egui::Ui;
use serde_json::{Value, json};

/// They work in a terminal too, which has the other keys.
const EVERYWHERE: [&str; 6] = ["panel", "changes", "files", "browser", "tasks", "terminal"];
/// A terminal keeps these keys for what runs in it.
const OUTSIDE: [&str; 8] = [
    "rename",
    "focus-composer",
    "thread-previous",
    "thread-next",
    "waiting-previous",
    "waiting-next",
    "project-previous",
    "project-next",
];

/// The only place where some keys count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Shell,
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    pub chord: Chord,
    pub place: Option<Place>,
}

/// What a command answers to.
#[derive(Clone, Debug, Default)]
pub struct Own {
    pub keys: Vec<Bound>,
    /// The file says something of it.
    pub is_custom: bool,
    /// Keys that the file gives it and that another has, which is named.
    pub refused: Option<(String, Chord)>,
    /// Those that the file gives it and that this window has no name for: they stay in the file.
    pub unread: Vec<Key>,
}

/// The keys of each command, as they are now.
pub struct Chords(Vec<(String, Own)>);

impl Default for Chords {
    fn default() -> Self {
        Self::of(None)
    }
}

impl Chords {
    /// Those of the window, with those a person chose. Of two commands that would answer to one press, the one that
    /// had the keys keeps them.
    pub fn of(chosen: Option<&Keybindings>) -> Self {
        let digits = (2..10).map(|digit| format!("thread-{digit}"));
        let all = ALL.iter().chain(SHELL).map(|command| command.id.to_string()).chain(digits);
        let entry = |id: &str| chosen.and_then(|chosen| chosen.bindings.get(id));
        let own = |id: String| {
            let keys = if entry(&id).is_some() { Vec::new() } else { first(&id) };
            (id, Own { keys, ..Own::default() })
        };
        let mut chords = Self(all.map(own).collect());
        for nth in 0..chords.0.len() {
            let id = chords.0[nth].0.clone();
            if let Some(entry) = entry(&id) {
                chords.0[nth].1 = chords.resolve(&id, entry.as_ref());
            }
        }
        chords
    }

    fn resolve(&self, id: &str, entry: Option<&keybindings::Keys>) -> Own {
        let (wanted, unread) = read(entry);
        let free = |key: &Bound| self.holder(id, *key).is_none();
        let mut keys: Vec<_> = wanted.iter().copied().filter(free).collect();
        let refused = wanted.iter().find_map(|key| Some((self.holder(id, *key)?.to_string(), key.chord)));
        if keys.is_empty() && refused.is_some() {
            keys = first(id).into_iter().filter(free).collect();
        }
        Own { keys, is_custom: true, refused, unread }
    }

    pub fn own(&self, id: &str) -> Option<&Own> {
        self.0.iter().find(|(known, _)| known == id).map(|(_, own)| own)
    }

    pub fn all(&self) -> impl Iterator<Item = (&str, &Own)> {
        self.0.iter().map(|(id, own)| (&**id, own))
    }

    /// The other command that has these keys where they would count.
    pub fn holder(&self, id: &str, key: Bound) -> Option<&str> {
        let meets = |other: &str, own: &Own| other != id && own.keys.iter().any(|held| meet((id, key), (other, *held)));
        self.all().find(|(other, own)| meets(other, own)).map(|(other, _)| other)
    }

    /// How the first keys of a command are written.
    pub fn label(&self, id: &str, french: bool) -> Option<String> {
        let key = self.own(id)?.keys.iter().find(|key| key.place != Some(Place::Shell))?;
        Some(key.chord.parts(french).join(" "))
    }

    /// The command whose keys were pressed. In a terminal, only a few are.
    pub fn pressed(&self, ui: &Ui, terminal: bool) -> Option<&str> {
        self.takes(ui, |id, own, key| match key.place {
            _ if id.starts_with("terminal-") => false,
            Some(place) => (place == Place::Shell) == terminal,
            None => !terminal || EVERYWHERE.contains(&id) || (own.is_custom && !key.chord.is_of_a_program()),
        })
    }

    /// The same of the commands of a terminal, for those that it may do now.
    pub fn in_shell(&self, ui: &Ui, may: impl Fn(&str, Chord) -> bool) -> Option<&str> {
        self.takes(ui, |id, _, key| id.starts_with("terminal-") && may(id, key.chord))
    }

    fn takes(&self, ui: &Ui, counts: impl Fn(&str, &Own, &Bound) -> bool) -> Option<&str> {
        ui.input_mut(|input| {
            let held = input.modifiers;
            let taken = input.events.iter().enumerate().find_map(|(at, event)| {
                let chord = Chord::of(event, held)?;
                let has =
                    |(id, own): &(&str, &Own)| own.keys.iter().any(|key| key.chord == chord && counts(id, own, key));
                Some((at, self.all().find(has)?.0))
            });
            let (at, id) = taken?;
            input.events.remove(at);
            Some(id)
        })
    }
}

/// The keys a command has until a person chooses.
fn first(id: &str) -> Vec<Bound> {
    let known = ALL.iter().chain(SHELL).find(|command| command.id == id);
    let key = known.map_or_else(|| id.replace("thread-", "alt+"), |command| command.key.into());
    let place = OUTSIDE.contains(&id).then_some(Place::Outside);
    Chord::parse(&key).map(|chord| Bound { chord, place }).into_iter().collect()
}

/// The keys in what the file says of a command, and those that are none here.
fn read(entry: Option<&keybindings::Keys>) -> (Vec<Bound>, Vec<Key>) {
    let all = match entry {
        None => Vec::new(),
        Some(keybindings::Keys::One(key)) => vec![Key::Anywhere(key.clone())],
        Some(keybindings::Keys::Several(keys)) => keys.clone(),
    };
    let (mut keys, mut unread) = (Vec::new(), Vec::new());
    for key in all {
        let place = |when: &str| if when == "terminal" { Place::Shell } else { Place::Outside };
        let (text, place) = match &key {
            Key::Anywhere(text) => (text, None),
            Key::Somewhere { key, when } => (key, Some(place(when))),
        };
        match Chord::parse(text) {
            Some(chord) => keys.push(Bound { chord, place }),
            None => unread.push(key),
        }
    }
    (keys, unread)
}

/// What the file has to say for a command to have these keys, beside those that are not read: nothing for those it has
/// at first.
pub fn entry(id: &str, keys: &[Bound], unread: &[Key]) -> Option<Value> {
    if keys == first(id) && unread.is_empty() {
        return None;
    }
    let one = |key: &Bound| {
        let text = key.chord.written().unwrap_or_default();
        let when = match key.place {
            None => return json!(text),
            Some(Place::Shell) => "terminal",
            Some(Place::Outside) => "outside-terminal",
        };
        json!({ "key": text, "when": when })
    };
    let mut all: Vec<_> = keys.iter().map(one).chain(unread.iter().map(|key| json!(key))).collect();
    Some(match all.len() {
        0 => Value::Null,
        1 if all[0].is_string() => all.remove(0),
        _ => all.into(),
    })
}

/// Whether one press reaches both.
pub fn meet((id, key): (&str, Bound), (other, held): (&str, Bound)) -> bool {
    key.chord == held.chord && reach(id, key.place) & reach(other, held.place) != 0
}

/// Where a press reaches the keys of a command: outside a terminal, in one, or in one once the terminal wants nothing
/// of it.
fn reach(id: &str, place: Option<Place>) -> u8 {
    const PAGE: u8 = 1;
    const SHELL: u8 = 2;
    const AFTER: u8 = 4;
    match place {
        _ if id.starts_with("terminal-") => SHELL,
        Some(Place::Shell) => SHELL,
        Some(Place::Outside) => PAGE,
        // The way out of a terminal comes before what the terminal has.
        None if id == "terminal" => PAGE | SHELL,
        None => PAGE | AFTER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn chosen(bindings: &[(&str, Option<&str>)]) -> Chords {
        let bindings: BTreeMap<_, _> = bindings
            .iter()
            .map(|(id, key)| ((*id).to_string(), key.map(|key| keybindings::Keys::One(key.into()))))
            .collect();
        Chords::of(Some(&Keybindings { path: String::new(), bindings, errors: Vec::new() }))
    }

    #[test]
    fn a_person_moves_a_key_and_takes_one_away() {
        let chords = chosen(&[("sidebar", Some("mod+b")), ("settings", None)]);
        let label = |id| chords.label(id, true);
        let held = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
        assert_eq!(label("sidebar"), Some(format!("{held} B")));
        assert_eq!(label("settings"), None);
        assert_eq!(label("browser"), Some(format!("{held} Maj J")), "the others stay");
    }

    #[test]
    fn keys_that_another_has_are_refused_where_both_would_count() {
        let chords = chosen(&[("sidebar", Some("mod+k"))]);
        let own = chords.own("sidebar").unwrap();
        assert_eq!(own.refused.as_ref().map(|(other, _)| &**other), Some("palette"));
        assert_eq!(own.keys, first("sidebar"), "it keeps its own");
        let key = |place| Bound { chord: Chord::parse("mod+n").unwrap(), place };
        assert_eq!(chords.holder("palette", key(None)), Some("new-thread"));
        assert_eq!(chords.holder("palette", key(Some(Place::Shell))), Some("terminal-new"));
        assert_eq!(chords.holder("terminal-close", key(None)), Some("terminal-new"));
    }

    #[test]
    fn what_is_written_is_no_more_than_what_differs() {
        assert_eq!(entry("rename", &first("rename"), &[]), None);
        assert_eq!(entry("rename", &[], &[]), Some(Value::Null));
        let key = |text, place| Bound { chord: Chord::parse(text).unwrap(), place };
        assert_eq!(entry("palette", &[key("alt+k", None)], &[]), Some(json!("alt+k")));
        let shell = [key("alt+k", None), key("f5", Some(Place::Shell))];
        assert_eq!(entry("palette", &shell, &[]), Some(json!(["alt+k", { "key": "f5", "when": "terminal" }])));
    }

    #[test]
    fn a_key_without_a_name_here_stays_in_the_file() {
        let several = ["mod+k", "mod+é"].map(|key| Key::Anywhere(key.into())).to_vec();
        let bindings = [("palette".to_string(), Some(keybindings::Keys::Several(several)))].into_iter().collect();
        let chords = Chords::of(Some(&Keybindings { path: String::new(), bindings, errors: Vec::new() }));
        let own = chords.own("palette").unwrap();
        assert_eq!((own.keys.len(), own.unread.len()), (1, 1));
        assert_eq!(entry("palette", &own.keys, &own.unread), Some(json!(["mod+k", "mod+é"])));
        assert_eq!(entry("palette", &[], &own.unread), Some(json!("mod+é")));
    }

    #[test]
    fn every_command_has_keys_that_are_read_and_no_two_the_same() {
        let written = ALL.iter().chain(SHELL).filter(|command| !command.key.is_empty()).count() + 8;
        let chords = Chords::default();
        assert_eq!(chords.all().map(|(_, own)| own.keys.len()).sum::<usize>(), written);
        for (id, own) in chords.all() {
            for key in &own.keys {
                assert_eq!(chords.holder(id, *key), None, "{id}");
            }
        }
    }
}
