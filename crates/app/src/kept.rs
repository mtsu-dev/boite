//! What the window remembers from one opening to the next: how the list is shown, and what is tried. A file of its own,
//! beside what the core keeps.

pub mod ahead;
mod carried;
pub mod copy;
mod place;
pub mod talks;

pub use carried::{Carried, DISMISSED, GLASS, Left, OLD_STARS, PRESENCE, STARS, is_local};
pub use place::{Known, On, Past, Spot};

use crate::{
    backdrop::Scenery,
    desk::{material::Material, opening::Place},
    disk,
    experiments::Experiments,
    habits::Habits,
    order::Display,
    panel::Layout,
    popover::Talls,
    presence::Shares,
    shown::sound::Loud,
    tabs::Tabs,
    terminal::Decks,
    texts::Text,
    theme,
    theme::palettes::Colours,
    words::Hours,
};
use api::{MessageId, MochiId, ProjectId, push::Kind, threads::PermissionMode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io,
    path::Path,
    thread::sleep,
};
use web_time::{Duration, Instant};

const FILE: &str = "window.json";
/// The last one that this window could not read whole.
const UNREAD: &str = "window.unread.json";
pub const UNREADABLE: Text = Text(
    "The settings of this window could not be read, so what you change in them lasts until Boite closes: {}",
    "Les réglages de cette fenêtre n'ont pas pu être lus : ce que vous y changez dure jusqu'à la fermeture de Boite. {}",
);
const NEW: &str = "window.new.json";
/// How long another program may keep the file from this one, at a start, and between two looks at it.
const HELD: Duration = Duration::from_secs(1);
const EACH: Duration = Duration::from_millis(20);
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
    /// The projects of which those at work are shown, when they are a part of their own.
    pub working: HashSet<ProjectId>,
    /// The projects as the person ordered them.
    pub order: Vec<ProjectId>,
    /// The categories that are folded, by their names as [`crate::order::key`] writes them, and the empty name for the
    /// projects that are in none. A window before this one wrote the ids they have on their machine.
    pub shut: HashSet<String>,
    /// The names of the categories as the person last ordered them here: where those of a machine stand among the others.
    pub category_order: Vec<String>,
    /// The machines in the order of the app before this window, this computer without a name. Those it does not have come
    /// after. None until what that app left was looked at for it.
    pub machine_order: Option<Vec<Past>>,
    /// The contacts stand beside the conversations.
    pub contacts: bool,
    /// The mochis are folded.
    pub mochis_shut: bool,
    /// The mochis as the person ordered them, each by the key of its core and its own.
    pub mochi_order: Vec<String>,
    /// Those whose conversations the person unfolded, by the same keys.
    pub mochis_open: HashSet<String>,
    /// The mochis whose desk was opened once beside their conversation, the last one at the end.
    pub desks: Vec<MochiId>,
    /// Those that are on.
    pub experiments: Experiments,
    /// The conversations that are open side by side.
    pub tabs: Tabs,
    pub panel: Layout,
    pub shells: Decks,
    /// What is left of the model in use shows at the foot of the list.
    pub pinned: bool,
    /// How tall a person made what the foot of the list opens.
    pub talls: Talls,
    pub look: Looks,
    pub voice: Voice,
    /// How loud what is heard here is.
    pub loud: Loud,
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
    /// The very hue that was chosen in the app before, in degrees: it had more of them. It counts while the accent is
    /// the one that is nearest to it, so that another choice takes its place.
    pub hue: Option<u16>,
    /// The colours that a person chose, by night and by day, in the place of those of Boite.
    pub dark: Option<Colours>,
    pub light: Option<Colours>,
    pub hours: Hours,
    /// Of a conversation.
    pub width: Width,
    /// Behind the window, where its system has something to put there.
    pub glass: Material,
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
            hue: None,
            dark: None,
            light: None,
            hours: Hours::System,
            width: Width::Comfortable,
            glass: Material::Acrylic,
            zoom: 100,
            cursor: Cursor::Bar,
            hides_bars: true,
            font: None,
            mono: None,
            backdrop: Scenery::Random,
        }
    }
}

impl Looks {
    /// The hue of the accent when it is none of those of the theme.
    pub fn own_hue(&self) -> Option<u16> {
        self.hue.filter(|hue| {
            let hue = f32::from(*hue);
            theme::nearest(hue) == self.accent && !theme::HUES.contains(&hue)
        })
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
        let read = |name| patient(|| disk::read(folder.join(name)));
        let bytes = read(FILE).unwrap_or_else(|error| {
            first = error.kind() == io::ErrorKind::NotFound;
            wrong = (!first).then_some(error);
            b"{}".to_vec()
        });
        let parts: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let mut kept: Self = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            // Another version may have written it: what is written next takes its place.
            wrong = disk::write(folder.join(UNREAD), &bytes).err();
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
        } else {
            if kept.machine_order.is_none() {
                kept = carried::mend(kept, folder);
            }
            // A window that was opened before hues were carried over took the nearest accent alone.
            if kept.look.hue.is_none() {
                kept.look.hue = carried::hue(folder);
            }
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
        disk::write(&new, serde_json::to_vec(self)?)?;
        Ok(disk::rename(new, folder.join(FILE))?)
    }
}

/// Reads a file that another program may hold for a moment, as an antivirus does with one that just changed.
pub fn patient<T>(read: impl Fn() -> io::Result<T>) -> io::Result<T> {
    // No other program is at the storage of a page, which has no other thread to wait on.
    if cfg!(target_arch = "wasm32") {
        return read();
    }
    let began = Instant::now();
    loop {
        match read() {
            Err(error) if error.kind() != io::ErrorKind::NotFound && began.elapsed() < HELD => sleep(EACH),
            read => return read,
        }
    }
}

/// A named part of a setting. What another version kept there may be no list of names: it makes room for one.
pub fn part_of<'a>(whole: &'a mut Value, name: &str) -> &'a mut Value {
    if !whole.is_object() {
        *whole = Value::Object(serde_json::Map::new());
    }
    &mut whole[name]
}

/// Puts a part in its place, or what can be read of it.
fn take(whole: &mut Value, at: &[&str], part: &Value) {
    let before = whole.clone();
    let place = at.iter().fold(&mut *whole, |place, name| part_of(place, name));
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
    use std::cell::Cell;
    use std::fs;

    #[test]
    fn a_file_that_is_held_for_a_moment_is_read_after_it() {
        let looks = Cell::new(0);
        let read = |why: io::ErrorKind| {
            looks.set(0);
            patient(|| {
                looks.set(looks.get() + 1);
                if looks.get() < 3 { Err(io::Error::from(why)) } else { Ok("whole") }
            })
        };
        assert_eq!(read(io::ErrorKind::PermissionDenied).unwrap(), "whole");
        assert_eq!(read(io::ErrorKind::NotFound).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(looks.get(), 1, "the first start waits for nothing");
    }

    #[test]
    fn a_setting_that_was_something_else_makes_room_for_its_parts() {
        for old in [json!(true), json!("some"), json!([1]), json!(null), json!({ "tokens": 1 })] {
            let mut whole = old;
            *["tokens"].into_iter().fold(&mut whole, part_of) = json!(2);
            assert_eq!(whole, json!({ "tokens": 2 }));
        }
    }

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
