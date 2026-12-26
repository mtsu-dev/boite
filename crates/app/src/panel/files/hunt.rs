//! A search through the whole folder of a conversation for what the filter misses: a few folders at a time, until a
//! person has seen enough.

use super::{Files, LISTED};
use crate::{
    app::Order,
    panel::{Asks, Wish, page::Rows},
    sheet::{Look, Sheet},
    texts::{CANCEL, Text},
    theme::{Face, TEXT_BODY, Theme, icon},
};
use api::files::{FileEntry, FileKind, List, ListParams};
use egui::{Align2, Rect, pos2, vec2};
use std::collections::VecDeque;

const SEARCH_ALL: Text = Text("Search the whole project", "Chercher dans tout le projet");
const SEARCHING: Text = Text("Searching the project, {} folders read", "Recherche dans le projet, {} dossiers lus");
const NONE_AT_ALL: Text = Text("Nothing in the project matches", "Rien dans le projet ne correspond");
const SO_FAR: Text = Text("Searched {} folders so far", "{} dossiers parcourus");
const GO_ON: Text = Text("Continue search", "Poursuivre la recherche");
const INCOMPLETE: Text = Text(
    "Incomplete search. Some folders could not be fully read.",
    "Recherche incomplète. Certains dossiers sont illisibles ou tronqués.",
);
const CANCELLED: Text = Text("Search cancelled", "Recherche annulée");

/// What the surface is told to do, by names no file has.
pub const BEGIN: &str = "//begin";
pub const MORE: &str = "//more";
pub const STOP: &str = "//stop";
/// How many folders are read before it asks whether to go on, and how many at once.
const BATCH: usize = 400;
const AT_ONCE: usize = 4;
const SKIPPED: [&str; 3] = [".git", ".boite", "node_modules"];

pub struct Hunt {
    word: String,
    left: VecDeque<String>,
    asked: usize,
    read: usize,
    /// It rests once it has read this many.
    until: usize,
    found: usize,
    /// A folder could not be read, or not all of it.
    misses: bool,
    how: How,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Runs,
    Rests,
    Ended,
    Stopped,
}

impl Hunt {
    pub fn new(word: String) -> Self {
        let left = VecDeque::from([String::new()]);
        Self { word, left, asked: 0, read: 0, until: BATCH, found: 0, misses: false, how: How::Runs }
    }

    pub fn more(&mut self) {
        (self.until, self.how) = (self.read + BATCH, How::Runs);
    }

    pub fn stop(&mut self) {
        self.how = How::Stopped;
    }

    /// The next folder to read, if it goes on now.
    fn next(&mut self) -> Option<String> {
        let goes = self.how == How::Runs && self.asked < AT_ONCE && self.read + self.asked < self.until;
        let next = self.left.pop_front_if(|_| goes);
        self.asked += usize::from(next.is_some());
        if self.asked == 0 && self.how == How::Runs {
            self.how = if self.left.is_empty() { How::Ended } else { How::Rests };
        }
        next
    }

    /// Notes what is in a folder. Says whether something in it is what was sought.
    fn heard(&mut self, found: Option<&[FileEntry]>) -> bool {
        (self.asked, self.read) = (self.asked - 1, self.read + 1);
        self.misses |= found.is_none_or(|found| found.len() >= LISTED);
        let before = self.found;
        for entry in found.unwrap_or_default() {
            if entry.kind == FileKind::Dir && !SKIPPED.contains(&&*entry.name) {
                self.left.push_back(entry.path.clone());
            }
            self.found += usize::from(entry.name.to_lowercase().contains(&self.word));
        }
        self.found > before
    }

    /// How it stands, and what a person can do about it, by the word on a button.
    fn says(&self, rows: &Rows) -> (Option<String>, Vec<(Text, &'static str)>) {
        let words = rows.set.words;
        let read = self.read.to_string();
        match self.how {
            How::Runs => (Some(words.fill(SEARCHING, &read)), vec![(CANCEL, STOP)]),
            How::Rests => (Some(words.fill(SO_FAR, &read)), vec![(GO_ON, MORE), (CANCEL, STOP)]),
            How::Stopped => (Some(words.say(CANCELLED).into()), vec![(SEARCH_ALL, BEGIN)]),
            How::Ended if self.misses => (Some(words.say(INCOMPLETE).into()), vec![(SEARCH_ALL, BEGIN)]),
            How::Ended if self.found == 0 => (Some(words.say(NONE_AT_ALL).into()), Vec::new()),
            How::Ended => (None, Vec::new()),
        }
    }
}

impl Files {
    /// Reads the next folders of the search. Those on the way to what it finds open.
    pub(super) fn hunt(&mut self, asks: &Asks) {
        let run = self.run;
        while let Some(path) = self.hunt.as_mut().and_then(Hunt::next) {
            asks.ask::<Self, List>(
                ListParams { thread_id: asks.thread, path: path.clone() },
                move |pane, found, asks| {
                    let Some(hunt) = pane.hunt.as_mut().filter(|hunt| pane.run == run && hunt.how != How::Stopped)
                    else {
                        return;
                    };
                    if hunt.heard(found.as_deref().ok()) {
                        pane.folders.insert(path.clone(), found);
                        pane.lead(path, asks);
                    }
                    pane.revision += 1;
                    pane.hunt(asks);
                },
            );
        }
    }

    /// Opens a folder and those it is in.
    fn lead(&mut self, path: String, asks: &Asks) {
        let mut way = path;
        while !way.is_empty() {
            self.page.open(&way);
            if !self.folders.contains_key(&way) {
                Self::list(asks, way.clone());
            }
            way.truncate(way.rfind('/').unwrap_or(0));
        }
    }
}

/// What is under the rows the filter left: how the search stands, or that there can be one when `none` is left.
pub fn foot(rows: &mut Rows, hunt: Option<&Hunt>, none: bool) {
    let (said, ways) = match hunt {
        Some(hunt) => hunt.says(rows),
        None if none => (None, vec![(SEARCH_ALL, BEGIN)]),
        None => return,
    };
    let (set, theme, middle) = (rows.set, rows.set.theme, rows.wide / 2.0);
    let mut sheet = Sheet::default();
    let mut top = 8.0;
    if let Some(said) = said {
        let said = set.text(said, Theme::text(Face::Text, TEXT_BODY, theme.muted), rows.wide - 32.0);
        let size = said.size();
        sheet.text(pos2(middle - size.x / 2.0, top), said);
        top += size.y + 8.0;
    }
    let named = |(name, key)| {
        let name = set.words.say(name);
        (name, set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), rows.wide - 60.0), key)
    };
    let ways: Vec<_> = ways.into_iter().map(named).collect();
    let mark = |key| if key == BEGIN { 20.0 } else { 0.0 };
    let wide: f32 = ways.iter().map(|(_, said, key)| said.size().x + 34.0 + mark(*key)).sum();
    let mut left = middle - wide / 2.0 + 4.0;
    for (name, said, key) in ways {
        let place = Rect::from_min_size(pos2(left, top), vec2(said.size().x + 26.0 + mark(key), 30.0));
        sheet.press(place, name, Look::Outline, Order::Panel(Wish::Flip(key.into())));
        if key == BEGIN {
            let mark = set.icon(icon::FOLDER_SEARCH, 13.0, theme.muted);
            sheet.mark(Align2::CENTER_CENTER, pos2(left + 19.0, place.center().y), mark);
        }
        sheet.mark(Align2::RIGHT_CENTER, pos2(place.right() - 13.0, place.center().y), said);
        left = place.right() + 8.0;
    }
    sheet.size.y += 10.0;
    rows.sheet(sheet);
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::Time;

    fn entry(path: &str, kind: FileKind) -> FileEntry {
        let name = path.rsplit('/').next().unwrap_or(path).into();
        FileEntry { name, path: path.into(), kind, bytes: None, modified_at: Time(0) }
    }

    #[test]
    fn a_search_rests_after_a_batch_and_says_what_it_missed() {
        let mut hunt = Hunt::new("lib".into());
        assert_eq!(hunt.next().as_deref(), Some(""), "it begins with the folder itself");
        let mut first: Vec<_> = (0..BATCH).map(|nth| entry(&format!("d{nth}"), FileKind::Dir)).collect();
        first.extend([entry("node_modules", FileKind::Dir), entry("LIB.md", FileKind::File)]);
        assert!(hunt.heard(Some(&first)), "the case of the letters is nothing");
        assert_eq!(hunt.left.len(), BATCH, "what was installed is not searched");
        while hunt.next().is_some() {
            assert!(!hunt.heard(Some(&[])));
        }
        assert!(hunt.how == How::Rests && hunt.read == BATCH, "it asks before it goes on");
        hunt.more();
        assert!(hunt.next().is_some() && !hunt.heard(None));
        assert!(hunt.next().is_none() && hunt.how == How::Ended && hunt.misses, "a folder could not be read");
    }
}
