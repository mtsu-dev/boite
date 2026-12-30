//! What the file of the keys says that makes no sense, in the words of a person: the core writes it for a log.

use super::{BARE, BARE_WHEEL, Hand, ON_WHEEL, UNKNOWN, said};
use crate::{chords, form::Form, sheet::Look, texts::Text, words::Words};
use api::keybindings::{Key, Keybindings};

const TITLE: Text = Text("Shortcuts not applied", "Raccourcis non appliqués");
const ABOUT: Text = Text(
    "Boite left these lines of the file out and did not change it. Record another shortcut for the command, or fix the file and save.",
    "Boite a laissé ces lignes du fichier de côté sans le modifier. Enregistrez un autre raccourci pour la commande, ou corrigez le fichier et enregistrez.",
);
const FOR: Text = Text("Not applied to \"{}\"", "Non appliqué à « {} »");
const WHOLE: Text = Text("The shortcuts file", "Le fichier des raccourcis");
const OTHER: Text = Text("Record another shortcut", "Enregistrer un autre raccourci");
const HELD: Text = Text(
    "{} for \"{command}\": \"{other}\" already runs on these keys.",
    "{} pour « {command} »\u{a0}: « {other} » utilise déjà ces touches.",
);
const NO_COMMAND: Text = Text("\"{}\" is not a Boite command.", "« {} » n'est pas une commande de Boite.");
const NOT_CHORD: Text = Text(
    "The value must be keys such as \"mod+shift+k\", or null to take the shortcut away.",
    "La valeur doit être des touches comme \"mod+shift+k\", ou null pour retirer le raccourci.",
);
/// How the core begins to say what is wrong with the whole file.
const FILE: [(&str, Text); 3] = [
    (
        "not valid JSON",
        Text(
            "The file is not valid JSON, so none of its lines apply.",
            "Le fichier n'est pas du JSON valide\u{a0}: aucune de ses lignes ne s'applique.",
        ),
    ),
    (
        "expected an object",
        Text(
            "The file must hold one object of command ids, so none of its lines apply.",
            "Le fichier doit contenir un seul objet d'identifiants de commande\u{a0}: aucune de ses lignes ne s'applique.",
        ),
    ),
    (
        "could not be read",
        Text(
            "Boite could not read the file, so the default shortcuts apply.",
            "Boite n'a pas pu lire le fichier\u{a0}: les raccourcis par défaut s'appliquent.",
        ),
    ),
];
/// And with the keys of one command.
const KEYS: [(&str, Text); 9] = [
    ("has no modifier: the wheel", BARE_WHEEL),
    ("has no modifier", BARE),
    ("names no key", NO_KEY),
    ("ends on a modifier", NO_KEY),
    ("names ", Text("The same key is named twice.", "La même touche est nommée deux fois.")),
    ("has an unknown key", UNKNOWN),
    (
        "has ",
        Text(
            "Only Ctrl, Alt, Shift or Win can come before the last key.",
            "Seuls Ctrl, Alt, Maj ou Win peuvent précéder la dernière touche.",
        ),
    ),
    ("is a key, and ", ON_WHEEL),
    (
        "is the wheel, ",
        Text(
            "This command runs on keys: give it a key with Ctrl, Alt or Win, not the wheel.",
            "Cette commande se lance au clavier\u{a0}: donnez-lui une touche avec Ctrl, Alt ou Win, pas la molette.",
        ),
    ),
];
const NO_KEY: Text = Text("There is no key after the modifiers.", "Il n'y a pas de touche après les modificateurs.");

/// A line that was left out: for which command, and why.
struct Line {
    command: Option<String>,
    keys: String,
    why: String,
}

/// They stand over the commands, each with a way to give the command other keys.
pub fn show(form: &mut Form, hand: &mut Hand, chosen: &Keybindings) {
    let words = form.view.set.words;
    let lines: Vec<_> =
        chosen.errors.iter().map(|error| explain(words, error)).chain(held(form)).chain(unread(form)).collect();
    if lines.is_empty() {
        return;
    }
    form.about(words.say(ABOUT));
    form.card(words.say(TITLE), |form| {
        for (nth, line) in lines.iter().enumerate() {
            let named = line.command.as_deref().and_then(|id| Some((id, chords::title(words, id)?)));
            let name = named.as_ref().map_or_else(|| words.say(WHOLE).into(), |(_, name)| words.fill(FOR, name));
            let under = [&*line.keys, &*line.why].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>();
            let under = under.join("\n");
            form.part(nth, true, |form| match named {
                Some((id, _)) => {
                    if form.button(&name, &under, words.say(OTHER), Look::Outline) {
                        hand.sought.clear();
                        hand.start(id, 0);
                    }
                }
                None => drop(form.line(&name, &under, 0.0)),
            });
        }
    });
}

/// The keys that the file gives to a command while another has them.
fn held(form: &Form) -> Vec<Line> {
    let words = form.view.set.words;
    let refused = form.view.store.chords.all().filter_map(|(id, own)| Some((id, own.refused.as_ref()?)));
    let line = |(id, (other, chord)): (&str, &(String, chords::Chord))| {
        let title = |id| chords::title(words, id).unwrap_or_default();
        let why = words.fill(HELD, said(words, *chord)).replace("{command}", &title(id));
        Line { command: Some(id.into()), keys: String::new(), why: why.replace("{other}", &title(other)) }
    };
    refused.map(line).collect()
}

/// Those that no key of this window is called.
fn unread(form: &Form) -> Vec<Line> {
    let words = form.view.set.words;
    let all = form.view.store.chords.all().flat_map(|(id, own)| own.unread.iter().map(move |key| (id, key)));
    let line = |(id, key): (&str, &Key)| {
        let (Key::Anywhere(keys) | Key::Somewhere { key: keys, .. }) = key;
        Line { command: Some(id.into()), keys: keys.clone(), why: words.say(UNKNOWN).into() }
    };
    all.map(line).collect()
}

fn explain(words: &Words, error: &str) -> Line {
    let raw = || Line { command: None, keys: String::new(), why: error.into() };
    let said = error.strip_prefix("keybindings.json: ").unwrap_or(error);
    let of =
        |all: &[(&str, Text)], said: &str| all.iter().find(|(start, _)| said.starts_with(start)).map(|(_, why)| *why);
    if let Some(why) = of(&FILE, said) {
        return Line { why: words.say(why).into(), ..raw() };
    }
    let Some((command, rest)) = said.strip_prefix('"').and_then(|said| said.split_once('"')) else {
        return raw();
    };
    if rest.starts_with(" is not a command") {
        return Line { why: words.fill(NO_COMMAND, command), ..raw() };
    }
    let rest = rest.trim_start_matches(": ");
    let rest = if rest.starts_with("key ") { rest.split_once(": ").map_or(rest, |(_, rest)| rest) } else { rest };
    let command = Some(command.to_string());
    match rest.strip_prefix('"').and_then(|rest| rest.split_once("\" ")) {
        Some((keys, why)) => match of(&KEYS, why) {
            Some(why) => Line { command, keys: keys.into(), why: chords::here(words.say(why)) },
            None => Line { command, ..raw() },
        },
        None if rest.starts_with("expected a chord") => {
            Line { command, keys: String::new(), why: words.say(NOT_CHORD).into() }
        }
        None => Line { command, ..raw() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_the_core_is_said_for_a_person() {
        let words = Words::of("en");
        let cases = [
            (r#"keybindings.json: "palette": "shift+k" has no modifier: a chord needs"#, "palette", "shift+k", BARE.0),
            (
                r#"keybindings.json: "palette": key 2: "mod+f25" has an unknown key "f25" (a"#,
                "palette",
                "mod+f25",
                UNKNOWN.0,
            ),
            (
                r#"keybindings.json: "zoom-wheel": "wheel" has no modifier: the wheel"#,
                "zoom-wheel",
                "wheel",
                BARE_WHEEL.0,
            ),
            (r#"keybindings.json: "palette": expected a chord string like"#, "palette", "", NOT_CHORD.0),
            (r#"keybindings.json: not valid JSON (eof)"#, "", "", FILE[0].1.0),
            (r#"keybindings.json: "fly" is not a command Boite has (the"#, "", "", r#""fly" is not a Boite command."#),
        ];
        for (error, command, keys, why) in cases {
            let line = explain(words, error);
            assert_eq!(line.command.unwrap_or_default(), command, "{error}");
            assert_eq!((&*line.keys, line.why), (keys, chords::here(why)), "{error}");
        }
    }
}
