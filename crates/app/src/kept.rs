//! What the window remembers from one opening to the next: how the list is shown, and what is tried. A file of its own,
//! beside what the core keeps.

mod carried;
pub mod copy;
mod place;

pub use carried::{Carried, DISMISSED, FOLDS, Left, OLD_STARS, PRESENCE, STARS, is_local};
pub use place::{Known, On, Past, Spot};

use crate::{
    backdrop::Scenery, desk::opening::Place, experiments::Experiments, habits::Habits, order::Display, panel::Layout,
    presence::Shares, tabs::Tabs, terminal::Decks, texts::Text, theme, theme::palettes::Colours, words::Hours,
};
use api::{MessageId, ProjectId, push::Kind, threads::PermissionMode};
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
    /// What the core knows this window by, across connections.
    pub app: String,
    /// The list is out of the way.
    pub hidden: bool,
    /// Closing the window hides it, where it can come back from.
    pub stays: bool,
    /// It starts when the person signs in. The system says whether it does.
    pub login: bool,
    /// Where the window was left, and how large.
    pub place: Option<Place>,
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
    /// The mochis as the person ordered them, each by the key of its core and its own.
    pub mochi_order: Vec<String>,
    /// Those that are on.
    pub experiments: Experiments,
    /// The conversations that are open side by side.
    pub tabs: Tabs,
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
    pub reading: Reading,
    pub habits: Habits,
    /// The version of the tour that was closed here, or 0.
    pub toured: u32,
    /// Whether the question about what is counted was put off.
    pub hushed: bool,
    /// What was written in the panel and not sent, by where.
    pub unsent: BTreeMap<String, String>,
    /// The releases that were put off.
    pub put_off: Vec<String>,
    /// What friends see beside how many agents work.
    pub presence: Shares,
    /// Where it was closed, once it was open.
    pub last: Option<Spot>,
    /// What the last conversation that began here may do without asking, and the next one will.
    pub mode: Option<PermissionMode>,
    /// The project that the person was in last, by the key of its core.
    pub latest: BTreeMap<String, ProjectId>,
    /// The machines that the app before this window reached, until each one is in the group.
    pub unlisted: Vec<Past>,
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

/// How a person reads a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reading {
    /// What changed files joins the other steps, and has no line of its own.
    pub grouped: bool,
    /// What changed in a file is open.
    pub diffs: bool,
    /// The name of a file leads to it.
    pub files: bool,
    /// A file opens in its own program, and not in the panel.
    pub outside: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Self { grouped: true, diffs: false, files: true, outside: false }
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
    /// Once that is tried out, a model that hears gets the sound, and not its words.
    pub raw: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Self { enabled: true, microphone: String::new(), raw: true }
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
    /// Of a terminal, unless its program asks for another.
    pub cursor: Cursor,
    /// The bars of what scrolls show only while the pointer is near.
    pub hides_bars: bool,
    /// The fonts of the computer for the text and for the code, by their names, in the place of ours.
    pub font: Option<String>,
    pub mono: Option<String>,
    /// What is behind a new conversation, while that is tried.
    pub backdrop: Scenery,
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
            cursor: Cursor::Bar,
            hides_bars: true,
            font: None,
            mono: None,
            backdrop: Scenery::Random,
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
pub enum Cursor {
    #[default]
    Bar,
    Block,
    Underline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    #[default]
    System,
    Dark,
    Light,
    /// The dark one, over a fade and its grain.
    Grain,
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
        let (mut wrong, mut first) = (None, false);
        let read = |name| fs::read(folder.join(name));
        let bytes = read(FILE).unwrap_or_else(|error| {
            first = error.kind() == io::ErrorKind::NotFound;
            wrong = (!first).then_some(error);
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
        if first {
            kept = carried::over(kept, folder);
        }
        if kept.app.is_empty() {
            kept.app = MessageId::new().to_string();
        }
        (kept, wrong)
    }

    /// Puts a part in its place, unless nobody here can read it.
    pub fn put(&mut self, at: &[&str], part: &Value) {
        let mut whole = serde_json::to_value(&*self).unwrap_or_default();
        take(&mut whole, at, part);
        *self = serde_json::from_value(whole).unwrap_or_else(|_| self.clone());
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
