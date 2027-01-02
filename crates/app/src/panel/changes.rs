//! What the agent changed in the files, what is not committed yet, and the pull requests with their checks: all of the
//! changes in one document, where a file is read as it comes near.

mod head;
mod review;

use super::{
    Asks, Layout, Pane, Surface, Wish,
    files::{changed, letter},
    page::{Code, Page, Rows},
};
use crate::{
    app::{Order, View},
    diff::{Change, LEADING, Laid, Ways},
    sheet::{Act, Look, Sheet, meta},
    texts::{MADE_HERE, MENTION, OPEN, Text},
    theme::icon,
    words::Words,
};
use api::{
    files::{ChangeDiff, FileParams, ListChanged},
    git::{Diff, DiffParams, GitChange, GitDiff, GitStatus, Status},
    pulls::{LinkParams, PullState, ReadReview, Review},
    threads::ThreadParams,
};
use egui::{Align2, Rect, Ui, UiBuilder, pos2, vec2};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

const BINARY: Text =
    Text("Binary file, nothing to show line by line", "Fichier binaire, rien à montrer ligne par ligne");
const TRUNCATED: Text = Text(
    "This file was cut short: the diff below is not the whole file.",
    "Ce fichier a été tronqué : le diff ci-dessous n'est pas le fichier entier.",
);
const PARTIAL: Text = Text(
    "This file changed after the agent edited it: below are its edits alone, not the whole file.",
    "Ce fichier a changé après les modifications de l'agent : voici ses modifications seules, pas le fichier entier.",
);
const PROGRAM: Text =
    Text("This file can now be run as a program.", "Ce fichier peut maintenant être exécuté comme un programme.");
const NO_PROGRAM: Text =
    Text("This file can no longer be run as a program.", "Ce fichier ne peut plus être exécuté comme un programme.");
const BLANKS: Text = Text("Only whitespace changed.", "Seuls des espaces ont changé.");
const WHOLE_LINES: Text = Text("Show the long lines in full", "Afficher les longues lignes en entier");
const CLEAN: Text = Text("Working tree clean", "Copie de travail propre");
const UNCOMMITTED: Text = Text("Not committed", "Non validé");
const NO_GIT: Text = Text(
    "No Git repository here: these are the files this conversation changed.",
    "Pas de dépôt Git ici : voici les fichiers que cette conversation a modifiés.",
);
const NO_CHANGES: Text =
    Text("This conversation has not changed any file yet", "Cette conversation n'a encore modifié aucun fichier");

#[derive(Default)]
pub struct Changes {
    page: Page,
    revision: u64,
    made: Option<Result<Vec<GitChange>, String>>,
    /// What git says, where there is a repository.
    status: Option<GitStatus>,
    /// All that was made here is not committed: one list says it.
    same: bool,
    /// Those that came in view, by the side they are of and their path.
    diffs: HashMap<String, Result<Seen, String>>,
    /// Those that were asked for since the changes were.
    asked: HashSet<String>,
    laid: HashMap<String, (Known, Code)>,
    ways: Ways,
    reviews: HashMap<String, Review>,
    /// How wide it is, which says whether two sides fit.
    wide: f32,
    /// The file that an agent wants a person to see.
    aim: Option<String>,
    /// How many times the two lists were asked for, and how many of the last two did not come yet.
    lists: (u64, u8),
}

/// A file as it was read.
struct Seen {
    change: Arc<Change>,
    binary: bool,
    truncated: bool,
    partial: bool,
    /// Whether it may be run now, when that changed.
    executable: Option<bool>,
}

/// What the lines of a file were laid out from.
type Known = (usize, Ways, bool, u32, (u64, usize));

const MADE: &str = "made ";
const NOW: &str = "now ";
/// With more files than this each is closed at first: a person looks for one among their names, which fit in the page.
const MANY: usize = 30;
/// Before the name of a file: that it is open among many, its lines, all of its long ones, and the wish to go to it.
const AMONG: &str = "among ";
const LINES: &str = "lines ";
const WHOLE: &str = "whole ";
const GO: &str = "go ";
const REFRESH: &str = "refresh";

impl Seen {
    fn of(diff: GitDiff, partial: bool) -> Self {
        let (binary, truncated, executable) = (diff.binary, diff.truncated, diff.executable);
        Self { change: Arc::new(Change::of(diff)), binary, truncated, partial, executable }
    }
}

impl Changes {
    fn read(&mut self, asks: &Asks, key: &str) {
        self.asked.insert(key.into());
        let (thread_id, key) = (asks.thread, key.to_string());
        let came = |pane: &mut Self, key, diff| {
            pane.diffs.insert(key, diff);
            pane.revision += 1;
        };
        if let Some(path) = key.strip_prefix(MADE) {
            let params = FileParams { thread_id, path: path.into() };
            let read = |diff: Result<api::files::AgentDiff, String>| diff.map(|told| Seen::of(told.diff, told.partial));
            asks.read::<Self, ChangeDiff, _>(params, read, move |pane, diff, _| came(pane, key, diff));
        } else if let Some(path) = key.strip_prefix(NOW) {
            let known = self.status.iter().flat_map(|status| &status.changes).find(|change| change.path == path);
            let old_path = Some(known.and_then(|change| change.old_path.clone()).into());
            let params = DiffParams { thread_id, path: path.into(), r#ref: None, old_path };
            let read = |diff: Result<GitDiff, String>| diff.map(|diff| Seen::of(diff, false));
            asks.read::<Self, Diff, _>(params, read, move |pane, diff, _| came(pane, key, diff));
        }
    }

    /// Those that a list has, by the side they are of: what is not committed, then what was made here.
    fn sides(&self) -> [(&'static str, Text, &[GitChange]); 2] {
        let made = self.made.as_ref().filter(|_| !self.same).and_then(|made| made.as_deref().ok()).unwrap_or_default();
        let now = self.status.as_ref().map(|status| &*status.changes).unwrap_or_default();
        [(NOW, UNCOMMITTED, now), (MADE, MADE_HERE, made)]
    }

    fn is_many(&self) -> bool {
        self.sides().iter().map(|(.., all)| all.len()).sum::<usize>() > MANY
    }

    /// What a press on a file turns. It has another name among many, where a file is closed until it is pressed: what a
    /// person opened or closed stays so when their number passes that.
    fn turns(&self, key: &str) -> String {
        if self.is_many() { format!("{AMONG}{key}") } else { key.into() }
    }

    /// Whether what was made here is closed at first, under what is not committed.
    fn is_second(&self) -> bool {
        !self.sides()[0].2.is_empty()
    }

    /// One of the lists came.
    fn came(&mut self, run: u64) {
        let made = self.made.iter().flatten().flatten();
        self.same = self.status.as_ref().is_some_and(|status| {
            let now: HashSet<_> = status.changes.iter().map(|change| &change.path).collect();
            made.into_iter().all(|change| now.contains(&change.path))
        });
        self.revision += 1;
        if self.lists.0 == run {
            self.lists.1 -= 1;
        }
    }

    /// Opens a file where it was folded, and brings it to the top.
    fn go(&mut self, view_name: &str, key: &str) {
        if key.starts_with(MADE) && self.status.is_some() && self.page.is_open(view_name) != self.is_second() {
            self.page.flip(view_name);
        }
        let turns = self.turns(key);
        if self.page.is_open(&turns) != self.is_many() {
            self.page.flip(&turns);
        }
        self.page.reach(key);
        self.revision += 1;
    }

    /// The side that has the file that an agent wants a person to see, its name, and the file on it.
    fn aimed(&self) -> Option<(Text, String)> {
        let path = self.aim.as_ref()?;
        let has = |all: &[GitChange]| all.iter().any(|change| change.path == *path);
        let (side, name, _) = self.sides().into_iter().find(|(.., all)| has(all))?;
        // What git says goes first, and may not have come.
        if side == MADE && self.lists.1 > 0 {
            return None;
        }
        Some((name, format!("{side}{path}")))
    }

    /// Goes there once that side came. When both did without the file, it did not change, and nobody is taken to it
    /// once it does.
    fn show_aim(&mut self, words: &Words) -> Option<()> {
        let found = self.aimed();
        if found.is_none() && self.lists.1 == 0 {
            self.aim = None;
        }
        let (name, key) = found?;
        self.aim = None;
        self.go(words.say(name), &key);
        Some(())
    }
}

impl Pane for Changes {
    fn ask(&mut self, asks: &Asks) {
        let thread_id = asks.thread;
        self.asked.clear();
        self.lists = (self.lists.0 + 1, 2);
        let run = self.lists.0;
        asks.ask::<Self, ListChanged>(ThreadParams { thread_id }, move |pane, made, _| {
            pane.made = Some(made.map(|made| made.changes));
            pane.came(run);
        });
        asks.ask::<Self, Status>(ThreadParams { thread_id }, move |pane, status, _| {
            // A folder without a repository has none.
            pane.status = status.ok();
            pane.came(run);
        });
        let pulls = asks.store.open.iter().flat_map(|open| &open.pulls).filter(|pull| pull.state == PullState::Open);
        for pull in pulls {
            let url = pull.url.clone();
            asks.ask::<Self, ReadReview>(LinkParams { thread_id, url: url.clone() }, |pane, review, _| {
                pane.reviews.extend(review.ok().map(|review| (url, review)));
                pane.revision += 1;
            });
        }
    }

    fn heed(&mut self, layout: &Layout) {
        self.revision += u64::from(self.ways != layout.ways);
        self.ways = layout.ways;
    }

    fn aim(&mut self, path: &str, asks: &Asks) {
        self.aim = Some(path.into());
        // It may have changed since the lists came.
        if self.lists.1 == 0 && self.aimed().is_none() {
            self.ask(asks);
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        if key == REFRESH {
            self.ask(asks);
        } else if let Some(file) = key.strip_prefix(LINES) {
            self.read(asks, file);
        } else if let Some((section, file)) = key.strip_prefix(GO).and_then(|key| key.split_once('\n')) {
            self.go(section, file);
        } else {
            self.page.flip(key);
        }
    }

    fn has_head(&self, _: &View) -> bool {
        true
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        self.top(ui, view, room, orders);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        self.show_aim(words);
        self.wide = ui.available_width();
        let mut page = std::mem::take(&mut self.page);
        ui.scope_builder(UiBuilder::new(), |ui| {
            page.show(ui, view, self.revision, orders, |rows| {
                let Some(made) = self.made.as_ref().map(|made| made.as_ref().map(|_| ())) else {
                    return rows.wait();
                };
                for pull in view.store.open.iter().flat_map(|open| &open.pulls) {
                    review::show(rows, view, pull, self.reviews.get(&pull.url));
                }
                let count = self.sides().map(|(.., all)| all.len());
                if self.status.is_none() {
                    match made {
                        Err(problem) => rows.none(problem),
                        Ok(()) if count[1] == 0 && self.lists.1 > 0 => rows.wait(),
                        Ok(()) if count[1] == 0 => rows.none(words.say(NO_CHANGES)),
                        Ok(()) if self.lists.1 == 0 => rows.none(words.say(NO_GIT)),
                        Ok(()) => {}
                    }
                    return self.files(rows, view, 1);
                }
                if count[0] == 0 {
                    rows.none(words.say(CLEAN));
                }
                self.files(rows, view, 0);
                if count[1] > 0 && rows.fold(words.say(MADE_HERE), count[1], count[0] > 0) {
                    self.files(rows, view, 1);
                }
            });
        });
        let near = page.near().filter_map(|name| name.strip_prefix(LINES)).filter(|file| !self.asked.contains(*file));
        orders.extend(near.map(|file| Order::Panel(Wish::Flip(format!("{LINES}{file}")))));
        self.page = page;
    }
}

impl Changes {
    /// Each file with its lines under it, unless it was folded.
    fn files(&mut self, rows: &mut Rows, view: &View, side: usize) {
        let (side, _, all) = self.sides()[side];
        let all = all.to_vec();
        let many = self.is_many();
        for change in &all {
            let key = format!("{side}{}", change.path);
            let turns = self.turns(&key);
            let open = rows.is_flipped(&turns) == many;
            let mut row = changed(view, change, Order::Panel(Wish::Flip(turns)));
            if let Some(Ok(seen)) = self.diffs.get(&key).filter(|_| change.additions.is_none()) {
                row.tally = seen.change.count;
            }
            // It opens where it changed.
            let line = self.diffs.get(&key).and_then(|seen| seen.as_ref().ok()?.change.first());
            let path = line.map_or(change.path.clone(), |line| format!("{}:{line}", change.path));
            let show = Order::Panel(Wish::Show(Surface::File(path)));
            row.tools = vec![
                (icon::AT, view.set.words.say(MENTION).into(), Act::Does(Order::Mention(change.path.clone()))),
                (icon::FILE, view.set.words.say(OPEN).into(), Act::Does(show)),
            ];
            row.mark = Some(letter(view.set.theme, change.status));
            row.lead = change.path.strip_suffix(&*row.title).unwrap_or_default().into();
            row.after.clear();
            (row.key, row.heads, row.banner) = (key.clone(), Some(open), true);
            rows.row(row);
            if open {
                self.lines(rows, view, &key, change);
            }
        }
    }

    fn lines(&mut self, rows: &mut Rows, view: &View, key: &str, change: &GitChange) {
        let (set, words) = (view.set, view.set.words);
        let name = format!("{LINES}{key}");
        let seen = match self.diffs.get(key) {
            Some(Ok(seen)) => seen,
            Some(Err(problem)) => return rows.note(&name, problem),
            None => {
                let lines = change.additions.unwrap_or_default() + change.deletions.unwrap_or_default();
                return rows.comes(&name, (lines + 6) as f32 * LEADING);
            }
        };
        if let Some(runs) = seen.executable {
            rows.note("", words.say(if runs { PROGRAM } else { NO_PROGRAM }));
        }
        if seen.binary {
            return rows.note(&name, words.say(BINARY));
        }
        for (_, said) in [(seen.partial, PARTIAL), (seen.truncated, TRUNCATED)].iter().filter(|(so, _)| *so) {
            rows.note("", words.say(*said));
        }
        let (ways, whole) = (self.ways.within(rows.wide), format!("{WHOLE}{key}"));
        let is_whole = rows.is_flipped(&whole);
        let known = (Arc::as_ptr(&seen.change).addr(), ways, is_whole, rows.wide.to_bits(), set.number());
        let code = match self.laid.get(key).filter(|(of, _)| *of == known) {
            Some((_, code)) => code.clone(),
            None => {
                let laid = Laid::of(set, seen.change.clone(), ways, is_whole, rows.wide);
                let code = Rc::new(RefCell::new(laid));
                self.laid.insert(key.into(), (known, code.clone()));
                code
            }
        };
        let (cut, none) = (code.borrow().cut, code.borrow().tall() == 0.0);
        if none && seen.change.is_any() {
            return rows.note(&name, words.say(BLANKS));
        }
        rows.code(&name, code);
        if cut {
            let (mut sheet, place) =
                (Sheet::default(), Rect::from_min_size(pos2(12.0, 2.0), vec2(rows.wide - 24.0, 30.0)));
            let said = words.say(WHOLE_LINES);
            sheet.press(place, said, Look::Bare, Order::Panel(Wish::Flip(whole)));
            sheet.mark(Align2::CENTER_CENTER, place.center(), meta(set, said, set.theme.suggestion));
            rows.sheet(sheet);
        }
    }
}
