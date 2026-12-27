//! What the window tells the core of itself, so that an agent speaks of a setting as the person reads it: its language,
//! what is on in it, and the name of each setting and page.

use super::{
    Page,
    lines::CARDS,
    table::{Control::Holds, Line},
    transcripts,
};
use crate::{
    experiments::Experiment,
    kept::Kept,
    texts::Text,
    updates::card::{ALONE, ALONE_KEY},
    words::Words,
};
use api::settings::{Language, Preferences};

/// The pages by the names that the core has for them.
const PAGES: [(&str, Page); 14] = [
    ("general", Page::General),
    ("appearance", Page::Appearance),
    ("keyboard", Page::Keyboard),
    ("voice", Page::Voice),
    ("accounts", Page::Accounts),
    ("plugins", Page::Mcp),
    ("brain", Page::Brain),
    ("usage", Page::Usage),
    ("limits", Page::Limits),
    ("task-manager", Page::Tasks),
    ("resources", Page::Resources),
    ("machines", Page::Machines),
    ("advanced", Page::Advanced),
    ("experiments", Page::Experiments),
];

/// The settings that no line of a page has.
const OTHERS: [(&str, Text); 2] = [("transcriptStorage", transcripts::TITLE), (ALONE_KEY, ALONE)];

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
fn keys(page: Page, line: &Line) -> impl Iterator<Item = String> {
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

/// All of it, as it is now.
pub fn told(kept: &Kept, words: &Words) -> Preferences {
    // A setting of several lines has the name of their card, unless one of them has it whole.
    let parts = CARDS.iter().flat_map(|card| card.lines.iter().filter_map(|line| Some((card.title?, line.key))));
    let parts = parts.filter_map(|(title, key)| Some((key.split_once('.')?.0.to_owned(), title)));
    let lines = CARDS.iter().flat_map(|card| card.lines.iter().map(|line| (card.page, line)));
    let lines = lines.flat_map(|(page, line)| keys(page, line).map(|key| (key, line.name)));
    let pages = PAGES.iter().map(|(name, page)| ((*name).to_owned(), page.name()));
    let others = OTHERS.iter().map(|(key, name)| ((*key).to_owned(), *name));
    let on = TRIED.iter().filter(|(one, ..)| kept.experiments.is_on(*one));
    let on = on.filter_map(|(.., key)| key.strip_prefix("experiment."));
    Preferences {
        app: kept.app.clone(),
        language: if words.french { Language::Fr } else { Language::En },
        experiments: api::rules::Items(on.map(str::to_owned).collect()),
        labels: parts
            .filter(|(key, _)| key != "window")
            .chain(lines)
            .chain(others)
            .chain(pages)
            .map(|(key, name)| (key, words.say(name).into()))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ("shortAnswers", "Réponses courtes"),
            #[cfg(any(windows, target_os = "macos"))]
            ("experiment.design", "Canvas design"),
            ("experiment.device-stream", "Flux en direct de l'appareil"),
            ("keyboard", "Clavier"),
            ("storageCleanup", "Worktrees"),
            ("cacheKeepalive", "Garder le cache de prompt au chaud"),
        ] {
            assert_eq!(told.labels[key], name);
        }
        assert!(told.labels.keys().all(|key| !key.starts_with("window")));
    }
}
