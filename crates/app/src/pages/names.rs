//! What the window tells the core of itself, so that an agent speaks of a setting as the person reads it: its language,
//! what is on in it, and the name of each setting and page.

use super::{
    Page,
    lines::CARDS,
    table::{Control::Holds, Line},
};
use crate::{
    experiments::Experiment,
    kept::Kept,
    texts::Text,
    updates::card::{ALONE, ALONE_KEY},
    words::Words,
};
use api::settings::{Language, Preferences};
use std::{borrow::Cow, collections::HashMap, mem, sync::LazyLock};

/// The pages by the names that the core has for them.
const PAGES: [(&str, Page); 14] = [
    ("general", Page::General),
    ("appearance", Page::Appearance),
    ("keyboard", Page::Keyboard),
    ("voice", Page::Voice),
    ("accounts", Page::Accounts),
    ("plugins", Page::Extensions),
    ("brain", Page::Brain),
    ("usage", Page::Usage),
    ("limits", Page::Limits),
    ("task-manager", Page::Tasks),
    ("resources", Page::Resources),
    ("machines", Page::Machines),
    ("advanced", Page::Advanced),
    ("experiments", Page::Experiments),
];

/// The setting that no line of a page has.
const OTHER: (&str, Text) = (ALONE_KEY, ALONE);

/// Those that one choice took the place of, which an older card names, and the card of an older machine.
const OLDER: [(&str, Text); 3] = [
    ("threadDoneRetentionDays", Text("Delete done conversations after", "Supprimer les conversations terminées après")),
    ("threadDeletionRetentionDays", Text("Keep deleted conversations for", "Garder les conversations supprimées")),
    ("transcriptStorage", Text("Conversation storage", "Stockage des conversations")),
];

/// Those of this window that the core knows, by the names it has for them.
const TRIED: [(Experiment, &str, &str); 6] = [
    (Experiment::DraftBackdrop, "draftBackdrop", "experiment.draft-backdrop"),
    (Experiment::SessionImport, "sessionImport", "experiment.session-import"),
    (Experiment::Design, "design", "experiment.design"),
    (Experiment::Categories, "categories", "experiment.project-categories"),
    (Experiment::RawAudio, "rawAudio", "experiment.raw-audio"),
    (Experiment::WorkDetails, "workDetails", "experiment.work-details"),
];

/// The names of a line: its key, and that of the experiment that it switches.
pub(super) fn keys(page: Page, line: &Line) -> impl Iterator<Item = String> {
    let tried = |name: &str| TRIED.iter().find(|(_, own, _)| *own == name).map(|(_, _, key)| (*key).to_owned());
    let experiment = match line.control {
        Holds(name) if line.key == "window.experiments" => tried(name),
        // `deviceStream` is the experiment `device-stream`.
        _ if page == Page::Experiments => {
            let dashed = |letter: char| {
                let dash = letter.is_ascii_uppercase().then_some('-');
                dash.into_iter().chain([letter.to_ascii_lowercase()])
            };
            Some(format!("experiment.{}", line.key.chars().flat_map(dashed).collect::<String>()))
        }
        _ => None,
    };
    // What this window keeps is not the core's.
    let own = (!line.key.contains('.')).then(|| line.key.to_owned());
    own.into_iter().chain(experiment)
}

/// What each setting and each page is called. The last name of a key is the one it has.
static NAMES: LazyLock<HashMap<String, Text>> = LazyLock::new(|| {
    // A setting of several lines has the name of their card, unless one of them has it whole.
    let parts = CARDS.iter().flat_map(|card| card.lines.iter().filter_map(|line| Some((card.title?, line.key))));
    let parts = parts.filter_map(|(title, key)| Some((key.split_once('.')?.0.to_owned(), title)));
    let lines = CARDS.iter().flat_map(|card| card.lines.iter().map(|line| (card.page, line)));
    let lines = lines.flat_map(|(page, line)| keys(page, line).map(|key| (key, line.name)));
    let pages = PAGES.iter().map(|(name, page)| ((*name).to_owned(), page.name()));
    parts.filter(|(key, _)| key != "window").chain(lines).chain([(OTHER.0.to_owned(), OTHER.1)]).chain(pages).collect()
});

/// What this window calls a setting, if it knows it.
pub fn name(key: &str) -> Option<Text> {
    let older = || OLDER.iter().find(|(named, _)| *named == key).map(|(_, name)| *name);
    NAMES.get(key).copied().or_else(older)
}

/// The key that a setting has now, where an older card has that of the experiment it was: `experiment.device-stream` is
/// `deviceStream`.
pub fn current(key: &str) -> Cow<'_, str> {
    let is_tried = TRIED.iter().any(|(.., named)| *named == key);
    let Some(id) = key.strip_prefix("experiment.").filter(|_| !is_tried) else { return key.into() };
    let mut begins = false;
    let letter = |letter: char| match mem::replace(&mut begins, letter == '-') {
        _ if letter == '-' => None,
        true => Some(letter.to_ascii_uppercase()),
        false => Some(letter),
    };
    let own: String = id.chars().filter_map(letter).collect();
    if name(&own).is_some() { own.into() } else { key.into() }
}

/// The page that the core calls so.
pub fn page(name: &str) -> Option<Page> {
    PAGES.iter().find(|(named, _)| *named == name).map(|(_, page)| *page)
}

/// The name that this window has for an experiment of its own, by the key of its setting.
pub fn experiment(key: &str) -> Option<&'static str> {
    // A system that cannot do it has no switch for it.
    TRIED.iter().find(|(.., named)| *named == key).filter(|_| name(key).is_some()).map(|(_, own, _)| *own)
}

/// All of it, as it is now.
pub fn told(kept: &Kept, words: &Words) -> Preferences {
    let on = TRIED.iter().filter(|(one, ..)| kept.experiments.is_on(*one));
    let on = on.filter_map(|(.., key)| key.strip_prefix("experiment."));
    Preferences {
        app: kept.app.clone(),
        language: if words.french { Language::Fr } else { Language::En },
        experiments: api::rules::Items(on.map(str::to_owned).collect()),
        labels: NAMES.iter().map(|(key, name)| (key.clone(), words.say(*name).into())).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_that_was_an_experiment_is_known_on_an_older_card() {
        for (key, now) in [
            ("experiment.device-stream", "deviceStream"),
            ("experiment.discord-presence", "discordPresence"),
            ("experiment.raw-audio", "experiment.raw-audio"),
            ("experiment.pinned-quotas", "experiment.pinned-quotas"),
            ("asyncQuestions", "asyncQuestions"),
        ] {
            assert_eq!(current(key), now);
        }
    }

    #[test]
    fn a_setting_has_the_name_that_the_person_reads() {
        let kept = Kept {
            app: "window-one".into(),
            experiments: serde_json::from_str(r#"["design", "wave"]"#).unwrap(),
            ..Kept::default()
        };
        let told = told(&kept, Words::of("fr"));
        assert_eq!(told.language, Language::Fr);
        assert_eq!(told.experiments.0, ["design"], "the core does not know the wave");
        assert!(told.labels.len() <= 120, "{} names", told.labels.len());
        for (key, name) in [
            ("asyncQuestions", "Laisser les agents poser des questions sans s'arrêter"),
            #[cfg(any(windows, target_os = "macos"))]
            ("experiment.design", "Canvas design"),
            ("experiment.device-stream", "Flux en direct de l'appareil"),
            ("keyboard", "Clavier"),
            ("storageCleanup", "Worktrees"),
            ("plugins", "Extensions"),
            ("cacheKeepalive", "Garder le cache de prompt au chaud"),
        ] {
            assert_eq!(told.labels[key], name);
        }
        assert!(told.labels.keys().all(|key| !key.starts_with("window")));
        assert_eq!(told.labels["conversationStorage"], "Garder les conversations");
        let older = "threadDoneRetentionDays";
        assert!(name(older).is_some() && !told.labels.contains_key(older), "only a card still names it");
    }
}
