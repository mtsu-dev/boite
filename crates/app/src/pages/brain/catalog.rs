//! What is in the folder: its instructions, its skills and its plugins, and what is wrong with one of them.

use super::Hand;
use crate::{
    app::Order,
    form::{CONTROL, Field, Form},
    sheet::icon_button,
    texts::{REFRESH, Text},
    theme::icon,
    words::Words,
};
use api::{
    Empty,
    brain::{Entry, Get, Kind, Status},
};
use egui::{Rect, pos2, vec2};

const CONTENTS: Text = Text("Contents", "Contenu");
const FILTER: Text = Text("Filter by name, path or description", "Filtrer par nom, chemin ou description");
const NO_MATCH: Text = Text("Nothing here matches the filter.", "Rien ici ne correspond au filtre.");
const NO_HEADER: Text = Text(
    "This SKILL.md needs a header with a name and a description, between two --- lines at its top:",
    "Ce SKILL.md doit commencer par un en-tête avec un nom et une description, entre deux lignes ---\u{a0}:",
);
const HEADER: Text = Text(
    "---\nname: my-skill\ndescription: What the skill does and when to use it.\n---",
    "---\nname: ma-competence\ndescription: Ce que fait la compétence et quand l'utiliser.\n---",
);
const TOO_BIG: Text = Text(
    "This file is larger than 64 KB, so it is left out. Shorten it or split it.",
    "Ce fichier dépasse 64\u{a0}Ko, il est donc ignoré. Raccourcissez-le ou découpez-le.",
);
const OUTSIDE: Text = Text(
    "This file links outside the brain folder, so it is left out. Move it into the folder.",
    "Ce fichier est un lien vers l'extérieur du dossier du cerveau, il est donc ignoré. Déplacez-le dans le dossier.",
);
const TOO_LARGE: Text = Text(
    "The instructions and skill catalog are larger than 128 KB together, so turns cannot start with them. Shorten the instruction files or remove skills.",
    "Les instructions et le catalogue de compétences dépassent 128\u{a0}Ko à eux deux\u{a0}: les tours ne peuvent pas démarrer avec. Raccourcissez les fichiers d'instructions ou retirez des compétences.",
);
const LINKS_OUT: Text = Text(
    "{} links outside the brain folder and is left out. Move what it points to into the folder.",
    "{} pointe hors du dossier du cerveau et est ignoré. Déplacez ce qu'il désigne dans le dossier.",
);
const TOO_MANY: Text = Text(
    "This folder holds more than 500 entries: only the first 500 are listed and shared.",
    "Ce dossier contient plus de 500 entrées\u{a0}: seules les 500 premières sont listées et partagées.",
);
const PLUGIN_HINT: Text = Text(
    "Detected here. Install plugins through their agent.",
    "Détectés ici. Installez les plugins depuis leur agent.",
);
/// Each part of the folder: its name, its sign, and what is said when it is empty.
const KINDS: [(Kind, Text, char, Text); 3] = [
    (
        Kind::Instructions,
        Text("Instructions", "Instructions"),
        icon::FILE_TEXT,
        Text(
            "No AGENTS.md, CLAUDE.md or GEMINI.md at the top of this folder.",
            "Aucun AGENTS.md, CLAUDE.md ou GEMINI.md à la racine de ce dossier.",
        ),
    ),
    (
        Kind::Skill,
        Text("Skills", "Compétences"),
        icon::SPARKLES,
        Text("No skills/<name>/SKILL.md in this folder.", "Aucun skills/<nom>/SKILL.md dans ce dossier."),
    ),
    (
        Kind::Plugin,
        Text("Plugins", "Plugins"),
        icon::PUZZLE,
        Text("Nothing detected in this category.", "Rien de détecté dans cette catégorie."),
    ),
];

pub fn show(form: &mut Form, mine: &mut Hand, status: &Status) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    form.card(words.say(CONTENTS), |form| {
        let count = |kind| status.entries.iter().filter(|entry| entry.kind == kind).count();
        let all: Vec<_> = KINDS
            .iter()
            .enumerate()
            .map(|(nth, (kind, name, ..))| (nth, format!("{}  {}", words.say(*name), count(*kind))))
            .collect();
        let chips = form.chips_in(form.wide() - CONTROL, &all, 0.0);
        let place = form.room(chips.tall + 20.0);
        let inside = place.with_min_y(place.top() + 10.0);
        if let Some(kind) = form.chips((inside, &chips), "", &all, Some(mine.kind)) {
            mine.kind = kind;
        }
        let end = pos2(place.right() - 14.0, inside.top() + 16.0);
        if icon_button(form.ui, set, end, icon::REFRESH, 15.0, words.say(REFRESH), mine.sent.is_none()) {
            form.orders.push(Order::learn::<Get>(Empty {}));
        }
        let sought = filter(form, status);
        for problem in &status.problems {
            form.note(&trouble(form.view.set.words, problem), theme.danger);
        }
        let Some((kind, _, sign, none)) = KINDS.get(mine.kind) else { return };
        let of_kind = status.entries.iter().filter(|entry| entry.kind == *kind);
        let mut shown = 0;
        for one in of_kind.filter(|entry| matches(entry, &sought)) {
            shown += 1;
            entry(form, *sign, one);
        }
        if shown == 0 {
            form.note(words.say(if count(*kind) > 0 { NO_MATCH } else { *none }), theme.muted);
        }
        if *kind == Kind::Plugin {
            form.remark(words.say(PLUGIN_HINT), theme.muted);
        }
    });
}

/// The words that are looked for: a folder can have hundreds of skills.
fn filter(form: &mut Form, status: &Status) -> Vec<String> {
    if status.entries.is_empty() {
        return Vec::new();
    }
    let name = form.view.set.words.say(FILTER);
    let place = form.more(CONTROL + 10.0);
    let look = Field { hint: name, sign: Some(icon::SEARCH), stays: true, ..Field::default() };
    let place = Rect::from_min_size(place.min, vec2(place.width(), CONTROL));
    form.write(place, name, "", look);
    form.held(name).unwrap_or_default().to_lowercase().split_whitespace().map(Into::into).collect()
}

fn matches(entry: &Entry, sought: &[String]) -> bool {
    if sought.is_empty() {
        return true;
    }
    let all = format!("{} {} {}", entry.name, entry.path, entry.description).to_lowercase();
    sought.iter().all(|word| all.contains(word))
}

fn entry(form: &mut Form, sign: char, entry: &Entry) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    if !form.entry(&entry.path, (sign, &entry.name), entry.error.is_some()) {
        return;
    }
    if !entry.description.is_empty() {
        form.remark(&entry.description, theme.muted);
    }
    form.remark(&entry.path, theme.muted);
    if let Some(why) = &entry.error {
        let known = known(why);
        form.remark(known.map_or(why, |known| words.say(known)), theme.danger);
        if known == Some(NO_HEADER) {
            form.remark(words.say(HEADER), theme.foreground);
        }
    }
}

/// What the core says of a file, in words that say what to change.
fn known(why: &str) -> Option<Text> {
    let is_header = why.ends_with("expected YAML frontmatter with name and description")
        || why.ends_with("must be a nonempty string");
    if is_header {
        Some(NO_HEADER)
    } else if why.contains(": expected a file of at most") {
        Some(TOO_BIG)
    } else {
        why.ends_with(": link points outside the brain folder").then_some(OUTSIDE)
    }
}

/// The same of the whole folder.
fn trouble(words: &Words, problem: &str) -> String {
    if let Some(path) = problem.strip_suffix(": link points outside the brain folder") {
        return words.fill(LINKS_OUT, path);
    }
    match problem {
        _ if problem.starts_with("Brain instructions and skill catalog exceed") => words.say(TOO_LARGE).into(),
        _ if problem.starts_with("Brain inventory reached") => words.say(TOO_MANY).into(),
        _ => match problem.split_once(": expected a file of at most") {
            Some((path, _)) => format!("{path}: {}", words.say(TOO_BIG)),
            None => problem.into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_wrong_with_a_file_says_what_to_change() {
        let too_big = "skills/a/SKILL.md: expected a file of at most 65536 bytes";
        assert_eq!(known(too_big), Some(TOO_BIG));
        assert_eq!(known("skills/a/SKILL.md: name must be a nonempty string"), Some(NO_HEADER));
        assert_eq!(known("skills/a/SKILL.md: link points outside the brain folder"), Some(OUTSIDE));
        assert_eq!(known("something else"), None);
        let said = trouble(Words::of("fr"), too_big);
        assert!(said.starts_with("skills/a/SKILL.md: Ce fichier dépasse"), "{said}");
    }

    #[test]
    fn every_word_of_the_filter_is_somewhere_in_what_it_finds() {
        let entry = Entry {
            kind: Kind::Skill,
            path: "skills/review/SKILL.md".into(),
            name: "review".into(),
            description: "Reads a change twice.".into(),
            error: None,
            disable_model_invocation: None,
        };
        let sought = |text: &str| matches(&entry, &text.split(' ').map(String::from).collect::<Vec<_>>());
        assert!(sought("twice review"));
        assert!(!sought("twice deploy"));
    }
}
