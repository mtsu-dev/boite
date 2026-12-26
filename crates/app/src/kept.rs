//! What the window remembers from one opening to the next: how the list is shown, and what is tried. A file of its own,
//! beside what the core keeps.

use crate::{
    experiments::Experiments, habits::Habits, order::Display, panel::Layout, terminal::Decks, texts::Text, theme,
    theme::palettes::Colours, words::Hours,
};
use api::{ProjectId, push::Kind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs, io,
    path::Path,
};

const FILE: &str = "window.json";
/// The last one that this window could not read whole.
const UNREAD: &str = "window.unread.json";
pub const UNREADABLE: Text = Text(
    "The settings of this window could not be read, so what you change in them lasts until Boite closes: {}",
    "Les réglages de cette fenêtre n'ont pas pu être lus : ce que vous y changez dure jusqu'à la fermeture de Boite. {}",
);
const NEW: &str = "window.new.json";
/// That of the desktop app that came before this window.
const OLD: &str = "shell-settings.json";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The list is out of the way.
    pub hidden: bool,
    /// Closing the window hides it, where it can come back from.
    pub stays: bool,
    /// It starts when the person signs in. The system says whether it does.
    pub login: bool,
    /// How wide a person pulled it.
    pub wide: Option<f32>,
    pub display: Display,
    pub folded: HashSet<ProjectId>,
    /// The projects as the person ordered them.
    pub order: Vec<ProjectId>,
    /// The categories that are folded, and the empty name for the projects that are in none.
    pub shut: HashSet<String>,
    /// The mochis are folded.
    pub mochis_shut: bool,
    /// Those that are on.
    pub experiments: Experiments,
    pub panel: Layout,
    pub shells: Decks,
    /// What is left of the model in use shows at the foot of the list.
    pub pinned: bool,
    pub look: Looks,
    pub voice: Voice,
    pub notices: Notices,
    /// The machines a person gave another name or sign than theirs, by the key of their core.
    pub machines: BTreeMap<String, Nickname>,
    pub cold: Cold,
    pub spelling: Spelling,
    pub habits: Habits,
    /// The version of the tour that was closed here, or 0.
    pub toured: u32,
    /// Whether the question about what is counted was put off.
    pub hushed: bool,
}

/// What a message does when a long conversation goes on after its provider forgot it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cold {
    #[default]
    Ask,
    Compact,
    Send,
}

/// Whether the words of a message are looked up in the dictionaries of the system.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spelling {
    pub on: bool,
    /// Those that the person says are right.
    pub words: BTreeSet<String>,
}

impl Default for Spelling {
    fn default() -> Self {
        Self { on: true, words: BTreeSet::new() }
    }
}

/// What a person is told of while they look elsewhere.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notices {
    pub on: bool,
    /// The kinds they turned off, so that one that comes later is on.
    pub muted: Vec<Kind>,
}

impl Default for Notices {
    fn default() -> Self {
        Self { on: true, muted: Vec::new() }
    }
}

impl Notices {
    pub fn has(&self, kind: Kind) -> bool {
        self.on && !self.muted.contains(&kind)
    }
}

/// How a person speaks here instead of typing.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub enabled: bool,
    /// The name of the one they chose, or nothing for that of the system.
    pub microphone: String,
}

impl Default for Voice {
    fn default() -> Self {
        Self { enabled: true, microphone: String::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Nickname {
    /// The one the machine gives itself, if empty.
    pub name: String,
    pub icon: String,
}

/// What a person chose of how the window looks, on any page.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub language: Language,
    pub theme: Tone,
    /// Its place among the hues of the theme.
    pub accent: usize,
    /// The colours that a person chose, by night and by day, in the place of those of Boite.
    pub dark: Option<Colours>,
    pub light: Option<Colours>,
    pub hours: Hours,
    /// Of a conversation.
    pub width: Width,
    /// In percent.
    pub zoom: u16,
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            language: Language::System,
            theme: Tone::System,
            accent: theme::ACCENT,
            dark: None,
            light: None,
            hours: Hours::System,
            width: Width::Comfortable,
            zoom: 100,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Width {
    #[default]
    Comfortable,
    Wide,
    Full,
}

impl Width {
    /// At most, in points.
    pub const fn points(self) -> f32 {
        match self {
            Self::Comfortable => theme::COLUMN,
            Self::Wide => 1180.0,
            Self::Full => f32::INFINITY,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    System,
    English,
    French,
}

impl Kept {
    /// Where the list ends.
    pub fn side(&self) -> f32 {
        self.wide.unwrap_or(theme::SIDEBAR)
    }

    /// As it was left, or as it is the first time. With what went wrong when something is there that would be lost: then
    /// nothing may be written in its place.
    pub fn read(folder: &Path) -> (Self, Option<io::Error>) {
        let mut wrong = None;
        let read = |name| fs::read(folder.join(name));
        let bytes = read(FILE).unwrap_or_else(|error| {
            wrong = Some(error).filter(|error| error.kind() != io::ErrorKind::NotFound);
            b"{}".to_vec()
        });
        let parts: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let mut kept: Self = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            // Another version may have written it: what is written next takes its place.
            wrong = fs::write(folder.join(UNREAD), &bytes).err();
            let mut whole = serde_json::to_value(Self::default()).unwrap_or_default();
            if let Value::Object(parts) = &parts {
                parts.iter().for_each(|(name, part)| take(&mut whole, &[name], part));
            }
            serde_json::from_value(whole).unwrap_or_default()
        });
        if parts.get("stays").is_none() {
            let old = read(OLD).ok().and_then(|old| serde_json::from_slice::<Value>(&old).ok());
            kept.stays = old.is_some_and(|old| old["close_to_tray"] == true);
        }
        (kept, wrong)
    }

    /// All of it or nothing, whatever happens meanwhile.
    pub fn write(&self, folder: &Path) -> anyhow::Result<()> {
        let new = folder.join(NEW);
        fs::write(&new, serde_json::to_vec(self)?)?;
        Ok(fs::rename(new, folder.join(FILE))?)
    }
}

/// Puts a part in its place, or what can be read of it.
fn take(whole: &mut Value, at: &[&str], part: &Value) {
    let before = whole.clone();
    let place = at.iter().fold(&mut *whole, |place, name| &mut place[*name]);
    let inside = place.is_object();
    *place = part.clone();
    if Kept::deserialize(&*whole).is_ok() {
        return;
    }
    *whole = before;
    if let Some(parts) = part.as_object().filter(|_| inside) {
        parts.iter().for_each(|(name, part)| take(whole, &[at, &[name]].concat(), part));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_part_that_nobody_reads_takes_nothing_else_away() {
        let folder = std::env::temp_dir().join(format!("boite-app-kept-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let details: Vec<_> = (0..17).collect();
        let written = json!({
            "hidden": true, "pinned": "often", "later": { "than": "this" },
            "look": { "zoom": 120, "accent": 3, "dark": { "roles": [1, 2, 3, 4, 5], "details": details } },
            "machines": { "one": { "name": "Desk" }, "two": 4 },
        });
        fs::write(folder.join(FILE), written.to_string()).unwrap();
        let (kept, wrong) = Kept::read(&folder);
        assert!(wrong.is_none());
        assert_eq!((kept.hidden, kept.pinned, kept.look.zoom, kept.look.accent), (true, false, 120, 3));
        assert!(kept.look.dark.is_none() && kept.machines.len() == 1);
        kept.write(&folder).unwrap();
        // All of it is there for the version that wrote it.
        assert_eq!(fs::read(folder.join(UNREAD)).unwrap(), written.to_string().into_bytes());
        assert!(Kept::read(&folder).0 == kept);
        fs::remove_dir_all(folder).unwrap();
    }
}
