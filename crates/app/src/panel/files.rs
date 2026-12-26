//! The files a conversation changed, then those of the folder it works in, a folder read once it is opened.

mod hunt;

use super::{
    Asks, Pane, Surface, Wish,
    page::{self, Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, View},
    menu,
    sheet::IS_COPIED,
    texts::{MADE_HERE, REFRESH, Text},
    theme::{Theme, icon},
};
use api::{
    files::{FileEntry, FileKind, List, ListChanged, ListParams},
    git::{GitChange, GitChangeStatus},
    threads::ThreadParams,
};
use egui::{Color32, Id, Rect, Ui, UiBuilder, pos2, vec2};
use hunt::Hunt;
use std::collections::BTreeMap;

const THIS_FOLDER: Text = Text("Files of the working folder", "Fichiers du répertoire de travail");
const FILTER_FILES: Text = Text("Filter the folders you opened", "Filtrer les dossiers ouverts");
const NO_MATCH: Text = Text("Nothing matches in the open folders", "Rien ne correspond dans les dossiers ouverts");
const EMPTY_FOLDER: Text =
    Text("The folder of this conversation is empty", "Le dossier de cette conversation est vide");

const CUT: Text = Text(
    "Only the first {} entries of this directory are listed.",
    "Seules les {} premières entrées de ce dossier sont listées.",
);
/// The core lists no more of a folder.
const LISTED: usize = 2000;
/// What the surface is told to read all again, by a name no file has.
const AGAIN: &str = "//again";

const RENAMED_FROM: Text = Text("Renamed from {}", "Renommé depuis {}");
const STAGED: Text = Text("Staged", "Indexé");

#[derive(Default)]
pub struct Files {
    page: Page,
    revision: u64,
    changed: Vec<GitChange>,
    /// What is in each folder that was opened, or why it cannot be read. The first one has no name.
    folders: BTreeMap<String, Result<Vec<FileEntry>, String>>,
    sought: String,
    /// The search through the whole folder for that, and another number for each: what an older one asked is not heard.
    hunt: Option<Hunt>,
    run: u64,
}

/// What shows of an opened folder.
enum Line<'a> {
    Entry(&'a FileEntry, usize),
    /// Why it cannot be read.
    Fails(&'a str),
    Comes,
    /// It has more than the core lists.
    Cut,
}

/// The name of a file, and the folder it is in.
pub fn split(path: &str) -> (&str, &str) {
    let (folder, name) = path.rsplit_once(['/', '\\']).unwrap_or(("", path));
    (name, folder)
}

pub fn open(path: &str) -> Order {
    Order::Panel(Wish::Show(Surface::File(path.into())))
}

impl Files {
    fn list(asks: &Asks, path: String) {
        asks.ask::<Self, List>(ListParams { thread_id: asks.thread, path: path.clone() }, |pane, found, _| {
            pane.folders.insert(path, found);
            pane.revision += 1;
        });
    }

    /// What a folder shows, `depth` folders in. One that is open stays for what the filter finds in it.
    fn lines<'a>(&'a self, rows: &Rows, sought: &str, path: &str, depth: usize, lines: &mut Vec<Line<'a>>) {
        let entries = match self.folders.get(path) {
            Some(Ok(entries)) => entries,
            _ if !sought.is_empty() => return,
            Some(Err(problem)) => return lines.push(Line::Fails(problem)),
            None => return lines.push(Line::Comes),
        };
        for entry in entries {
            let from = lines.len();
            lines.push(Line::Entry(entry, depth));
            if entry.kind == FileKind::Dir && rows.is_flipped(&entry.path) {
                self.lines(rows, sought, &entry.path, depth + 1, lines);
            }
            if lines.len() == from + 1 && !entry.name.to_lowercase().contains(sought) {
                lines.pop();
            }
        }
        if entries.len() >= LISTED && sought.is_empty() {
            lines.push(Line::Cut);
        }
    }

    fn tree(&self, rows: &mut Rows) {
        let (words, sought) = (rows.set.words, self.sought.trim().to_lowercase());
        let mut lines = Vec::new();
        self.lines(rows, &sought, "", 0, &mut lines);
        for line in &lines {
            match line {
                Line::Entry(entry, depth) => rows.row(self::entry(rows, entry, *depth)),
                Line::Fails(problem) => rows.none(problem),
                Line::Comes => rows.wait(),
                Line::Cut => rows.none(&words.fill(CUT, LISTED.to_string())),
            }
        }
        if lines.is_empty() {
            rows.none(words.say(if sought.is_empty() { EMPTY_FOLDER } else { NO_MATCH }));
        }
        if !sought.is_empty() {
            hunt::foot(rows, self.hunt.as_ref(), lines.is_empty());
        }
    }
}

/// A line of the tree.
fn entry(rows: &Rows, entry: &FileEntry, depth: usize) -> Row {
    let folder = (entry.kind == FileKind::Dir).then(|| rows.is_flipped(&entry.path));
    let mark = if folder.is_some() { icon::FOLDER } else { icon::FILE };
    let flips = folder.map(|_| Order::Panel(Wish::Flip(entry.path.clone())));
    Row {
        // Not the title, which others may have too.
        key: format!("./{}", entry.path),
        mark: Some(Mark::Icon(mark, rows.set.theme.muted)),
        title: entry.name.clone(),
        end: entry.bytes.map(|bytes| rows.set.words.weight(bytes)).unwrap_or_default(),
        order: Some(flips.unwrap_or_else(|| open(&entry.path))),
        path: entry.path.clone(),
        folder,
        // The chevron of a folder stands before its mark.
        depth: depth + 1,
        ..Row::default()
    }
}

impl Pane for Files {
    fn ask(&mut self, asks: &Asks) {
        asks.ask::<Self, ListChanged>(ThreadParams { thread_id: asks.thread }, |pane, found, _| {
            pane.changed = found.map(|found| found.changes).unwrap_or_default();
            pane.revision += 1;
        });
        Self::list(asks, String::new());
        self.folders.keys().filter(|path| !path.is_empty()).for_each(|path| Self::list(asks, path.clone()));
    }

    fn aim(&mut self, path: &str, asks: &Asks) {
        self.sought.clear();
        let ends = path.match_indices('/').map(|(end, _)| end).chain([path.len()]);
        for folder in ends.map(|end| &path[..end]).filter(|folder| !folder.is_empty()) {
            if !self.page.is_open(folder) {
                self.page.flip(folder);
                Self::list(asks, folder.into());
            }
        }
        self.page.reach(&format!("./{path}"));
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        self.revision += 1;
        match key {
            AGAIN => {
                self.hunt = None;
                return self.ask(asks);
            }
            hunt::BEGIN => {
                (self.hunt, self.run) = (Some(Hunt::new(self.sought.trim().to_lowercase())), self.run + 1);
                return self.hunt(asks);
            }
            hunt::MORE => {
                self.hunt.iter_mut().for_each(Hunt::more);
                return self.hunt(asks);
            }
            hunt::STOP => return self.hunt.iter_mut().for_each(Hunt::stop),
            _ => {}
        }
        self.page.flip(key);
        if self.page.is_open(key) && self.folders.values().flatten().flatten().any(|entry| entry.path == key) {
            Self::list(asks, key.into());
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let (head, list) = ui.max_rect().split_top_bottom_at_y(ui.max_rect().top() + 48.0);
        let again = pos2(head.right() - 24.0, head.center().y);
        if menu::small(ui, view.set, Id::unique("read files"), again, icon::REFRESH, words.say(REFRESH)).clicked() {
            orders.push(Order::Panel(Wish::Flip(AGAIN.into())));
        }
        let place = Rect::from_min_max(head.min + vec2(10.0, 7.0), head.max - vec2(44.0, 7.0));
        let before = self.sought.clone();
        page::field(ui, view.set, place, (icon::SEARCH, words.say(FILTER_FILES)), &mut self.sought);
        if before != self.sought {
            (self.hunt, self.revision) = (None, self.revision + 1);
        }
        let mut page = std::mem::take(&mut self.page);
        page.walk(ui, orders);
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            page.show(ui, view, self.revision, orders, |rows| {
                if !self.changed.is_empty() && rows.section(words.say(MADE_HERE), self.changed.len()) {
                    self.changed.iter().for_each(|change| {
                        let row = changed(view, change, open(&change.path));
                        rows.row(Row { path: change.path.clone(), ..row });
                    });
                }
                if rows.section(words.say(THIS_FOLDER), 0) {
                    self.tree(rows);
                }
            });
        });
        self.page = page;
    }
}

/// A file that changed, with how many of its lines did.
pub fn changed(view: &View, change: &GitChange, order: Order) -> Row {
    let words = view.set.words;
    let (name, folder) = split(&change.path);
    let (mark, ink) = sign(view.set.theme, change.status);
    let mut tip = vec![change.path.clone(), words.say(said(change.status)).into()];
    tip.extend(change.old_path.as_ref().map(|old| words.fill(RENAMED_FROM, old)));
    tip.extend(change.staged.then(|| words.say(STAGED).into()));
    Row {
        mark: Some(Mark::Icon(mark, ink)),
        title: name.into(),
        after: folder.into(),
        tally: (change.additions.unwrap_or_default() as usize, change.deletions.unwrap_or_default() as usize),
        order: Some(order),
        tip: tip.join("\n"),
        ..Row::default()
    }
}

/// How a file changed, by a mark and its colour.
pub fn sign(theme: &Theme, status: GitChangeStatus) -> (char, Color32) {
    use GitChangeStatus::{Added, Conflict, Copied, Deleted, Modified, Renamed, Untracked};
    match status {
        Added | Untracked | Copied => (icon::PLUS, theme.success),
        Modified => (icon::PENCIL, theme.muted),
        Renamed => (icon::ARROW_RIGHT, theme.muted),
        Deleted => (icon::TRASH, theme.danger),
        Conflict => (icon::WARNING, theme.danger),
    }
}

const fn said(status: GitChangeStatus) -> Text {
    match status {
        GitChangeStatus::Added => Text("Added", "Ajouté"),
        GitChangeStatus::Modified => Text("Modified", "Modifié"),
        GitChangeStatus::Deleted => Text("Deleted", "Supprimé"),
        GitChangeStatus::Renamed => Text("Renamed", "Renommé"),
        GitChangeStatus::Copied => IS_COPIED,
        GitChangeStatus::Untracked => Text("Untracked", "Non suivi"),
        GitChangeStatus::Conflict => Text("Conflict", "Conflit"),
    }
}
