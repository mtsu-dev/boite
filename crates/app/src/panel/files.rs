//! The files a conversation changed, then those of the folder it works in, a folder read once it is opened.

use super::{
    Asks, Pane, Surface, Wish,
    page::{self, Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, View},
    texts::{MADE_HERE, Text},
    theme::icon,
};
use api::{
    files::{FileEntry, FileKind, List, ListChanged, ListParams},
    git::GitChange,
    threads::ThreadParams,
};
use egui::{Rect, Ui, UiBuilder, vec2};
use std::collections::BTreeMap;

const THIS_FOLDER: Text = Text("Files of the working folder", "Fichiers du répertoire de travail");
const FILTER_FILES: Text = Text("Filter the loaded lines", "Filtrer les lignes chargées");
const EMPTY_FOLDER: Text =
    Text("The folder of this conversation is empty", "Le dossier de cette conversation est vide");

#[derive(Default)]
pub struct Files {
    page: Page,
    revision: u64,
    changed: Vec<GitChange>,
    /// What is in each folder that was opened, or why it cannot be read. The first one has no name.
    folders: BTreeMap<String, Result<Vec<FileEntry>, String>>,
    sought: String,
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

    fn folder(&self, rows: &mut Rows, path: &str, depth: usize) {
        let entries = match self.folders.get(path) {
            Some(Ok(entries)) if entries.is_empty() && depth == 0 => {
                return rows.none(rows.set.words.say(EMPTY_FOLDER));
            }
            Some(Ok(entries)) => entries,
            Some(Err(problem)) => return rows.none(problem),
            None => return rows.wait(),
        };
        let theme = rows.set.theme;
        let sought = self.sought.trim().to_lowercase();
        for entry in entries {
            let is_folder = entry.kind == FileKind::Dir;
            let open = is_folder && rows.is_flipped(&entry.path);
            if open || entry.name.to_lowercase().contains(&sought) {
                let (mark, order) = match entry.kind {
                    FileKind::Dir if open => (icon::CHEVRON_DOWN, Order::Panel(Wish::Flip(entry.path.clone()))),
                    FileKind::Dir => (icon::CHEVRON_RIGHT, Order::Panel(Wish::Flip(entry.path.clone()))),
                    FileKind::File => (icon::FILE, self::open(&entry.path)),
                };
                rows.row(Row {
                    mark: Some(Mark::Icon(mark, theme.muted)),
                    title: entry.name.clone(),
                    end: entry.bytes.map(|bytes| rows.set.words.weight(bytes)).unwrap_or_default(),
                    order: Some(order),
                    depth,
                    ..Row::default()
                });
            }
            if open {
                self.folder(rows, &entry.path, depth + 1);
            }
        }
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

    fn flip(&mut self, key: &str, asks: &Asks) {
        self.page.flip(key);
        if self.page.is_open(key) && self.folders.values().flatten().flatten().any(|entry| entry.path == key) {
            Self::list(asks, key.into());
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let (head, list) = ui.max_rect().split_top_bottom_at_y(ui.max_rect().top() + 48.0);
        let place = Rect::from_center_size(head.center(), head.size() - vec2(20.0, 14.0));
        let before = self.sought.clone();
        page::field(ui, view.set, place, (icon::SEARCH, words.say(FILTER_FILES)), &mut self.sought);
        self.revision += u64::from(before != self.sought);
        let mut page = std::mem::take(&mut self.page);
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            page.show(ui, view, self.revision, orders, |rows| {
                if !self.changed.is_empty() && rows.section(words.say(MADE_HERE), self.changed.len()) {
                    self.changed.iter().for_each(|change| rows.row(changed(view, change, open(&change.path))));
                }
                if rows.section(words.say(THIS_FOLDER), 0) {
                    self.folder(rows, "", 0);
                }
            });
        });
        self.page = page;
    }
}

/// A file that changed, with how many of its lines did.
pub fn changed(view: &View, change: &GitChange, order: Order) -> Row {
    use api::git::GitChangeStatus::{Added, Conflict, Copied, Deleted, Modified, Renamed, Untracked};
    let theme = view.set.theme;
    let (name, folder) = split(&change.path);
    let (mark, ink) = match change.status {
        Added | Untracked | Copied => (icon::PLUS, theme.success),
        Modified => (icon::PENCIL, theme.muted),
        Renamed => (icon::ARROW_RIGHT, theme.muted),
        Deleted => (icon::TRASH, theme.danger),
        Conflict => (icon::WARNING, theme.danger),
    };
    Row {
        mark: Some(Mark::Icon(mark, ink)),
        title: name.into(),
        after: folder.into(),
        tally: (change.additions.unwrap_or_default() as usize, change.deletions.unwrap_or_default() as usize),
        order: Some(order),
        tip: change.path.clone(),
        ..Row::default()
    }
}
