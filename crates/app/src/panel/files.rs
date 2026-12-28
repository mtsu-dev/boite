//! The files a conversation changed, then those of the folder it works in, a folder read once it is opened.

mod hunt;

use super::{
    Asks, Pane, Surface, Wish,
    page::{self, Mark, Page, Row, Rows},
    strip,
};
use crate::{
    app::{Order, View},
    phone,
    sheet::{IS_COPIED, Look, press},
    texts::{MADE_HERE, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    files::{FileEntry, FileKind, List, ListChanged, ListParams},
    git::{GitChange, GitChangeStatus},
    threads::ThreadParams,
};
use egui::{Color32, Id, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use hunt::Hunt;
use std::collections::BTreeMap;

const THIS_FOLDER: Text = Text("Files of the working directory", "Fichiers du répertoire de travail");
const FILTER_FILES: Text = Text("Filter files", "Filtrer les fichiers");
const FILTER_HINT: Text = Text("Filter the folders you opened", "Filtrer les dossiers ouverts");
const NO_MATCH: Text = Text("Nothing matches in the open folders", "Rien ne correspond dans les dossiers ouverts");
const EMPTY_FOLDER: Text = Text("This conversation's folder is empty", "Le dossier de cette conversation est vide");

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
    /// What is in each folder that was opened, or why it cannot be read, once it came. The first one has no name.
    folders: BTreeMap<String, Option<Result<Vec<FileEntry>, String>>>,
    sought: String,
    /// The whole path of the folder is written under its name.
    is_told: bool,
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
            pane.folders.insert(path, Some(found));
            pane.revision += 1;
        });
    }

    /// Asks for what is in a folder. It is known from now on, for `ask` to ask again if the answer is not heard.
    fn read(&mut self, asks: &Asks, path: &str) {
        self.folders.entry(path.into()).or_default();
        Self::list(asks, path.into());
    }

    /// What a folder shows, `depth` folders in. One that is open stays for what the filter finds in it.
    fn lines<'a>(&'a self, rows: &Rows, sought: &str, path: &str, depth: usize, lines: &mut Vec<Line<'a>>) {
        let entries = match self.folders.get(path) {
            Some(Some(Ok(entries))) => entries,
            _ if !sought.is_empty() => return,
            Some(Some(Err(problem))) => return lines.push(Line::Fails(problem)),
            _ => return lines.push(Line::Comes),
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
    let (mark, ink) = match folder {
        Some(open) => (if open { icon::FOLDER_OPEN } else { icon::FOLDER }, rows.set.theme.accent),
        None => (kind(&entry.name), rows.set.theme.muted),
    };
    let flips = folder.map(|_| Order::Panel(Wish::Flip(entry.path.clone())));
    Row {
        // Not the title, which others may have too.
        key: format!("./{}", entry.path),
        mark: Some(Mark::Icon(mark, ink)),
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

/// The mark of a file, by what its name ends with.
fn kind(name: &str) -> char {
    let end = name.rsplit_once('.').map_or("", |(_, end)| end).to_ascii_lowercase();
    match &*end {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif" | "bmp" | "ico" => icon::FILE_IMAGE,
        "mp4" | "webm" | "mov" | "mkv" | "avi" | "m4v" => icon::FILM,
        "wav" | "mp3" | "ogg" | "flac" | "m4a" | "aac" | "opus" => icon::MUSIC,
        _ => icon::FILE_TEXT,
    }
}

impl Files {
    /// The project whose folder it is. A press writes where that is, which its tip says too.
    fn root(&mut self, ui: &Ui, view: &View, head: Rect) {
        let (set, theme) = (view.set, view.set.theme);
        let Some(thread) = view.shown.thread().and_then(|thread| view.store.thread(thread)) else { return };
        let project = thread.project_id.and_then(|id| view.store.project(id));
        let name = project.map_or_else(|| split(&thread.cwd).0, |project| &project.name);
        let format = Theme::text(Face::Text, TEXT_META, theme.foreground);
        let line = set.line(name, format, (head.width() - 60.0).max(0.0));
        let place = Rect::from_min_size(pos2(head.left(), head.center().y - 15.0), vec2(line.size().x + 24.0, 30.0));
        let pressed = press(ui, Id::unique("whole folder"), place, name, Look::Bare, theme);
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(self.is_told));
        let mark = set.icon(icon::TREE, 13.0, theme.foreground);
        ui.painter().galley(pos2(place.left(), head.center().y - mark.size().y / 2.0), mark, theme.foreground);
        ui.painter().galley(pos2(place.left() + 17.0, head.center().y - line.size().y / 2.0), line, theme.foreground);
        self.is_told ^= pressed.on_hover_text(&thread.cwd).clicked();
    }

    /// Where the folder is, once it was asked for. Says where it ends.
    fn told_path(&self, ui: &Ui, view: &View, top: f32) -> f32 {
        let thread = view.shown.thread().and_then(|thread| view.store.thread(thread));
        let Some(thread) = thread.filter(|_| self.is_told) else { return top };
        let muted = view.set.theme.muted;
        let wide = ui.max_rect().width() - 24.0;
        let said = view.set.text(&*thread.cwd, Theme::text(Face::Text, TEXT_META, muted), wide);
        let place = Rect::from_min_size(pos2(ui.max_rect().left() + 12.0, top + 4.0), said.size());
        let read = ui.interact(place, Id::unique("where the folder is"), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, &thread.cwd));
        ui.painter().galley(place.min, said, muted);
        place.bottom() + 4.0
    }
}

impl Pane for Files {
    fn ask(&mut self, asks: &Asks) {
        asks.ask::<Self, ListChanged>(ThreadParams { thread_id: asks.thread }, |pane, found, _| {
            pane.changed = found.map(|found| found.changes).unwrap_or_default();
            pane.revision += 1;
        });
        self.folders.entry(String::new()).or_default();
        self.folders.keys().for_each(|path| Self::list(asks, path.clone()));
    }

    fn aim(&mut self, path: &str, asks: &Asks) {
        self.sought.clear();
        let ends = path.match_indices('/').map(|(end, _)| end).chain([path.len()]);
        for folder in ends.map(|end| &path[..end]).filter(|folder| !folder.is_empty()) {
            if !self.page.is_open(folder) {
                self.page.flip(folder);
                self.read(asks, folder);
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
        let mut entries = self.folders.values().flatten().flatten().flatten();
        if self.page.is_open(key) && entries.any(|entry| entry.path == key) {
            self.read(asks, key);
        }
    }

    fn has_head(&self, _: &View) -> bool {
        true
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        self.root(ui, view, room);
        strip::again(ui, view.set, room, AGAIN, orders);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let whole = ui.max_rect();
        let top = self.told_path(ui, view, whole.top());
        let tall = if phone::is_on(ui.ctx()) { phone::BUTTON } else { 26.0 };
        let place = Rect::from_x_y_ranges(whole.x_range().shrink(6.0), top + 6.0..=top + 6.0 + tall);
        let list = whole.with_min_y(place.bottom() + 8.0);
        let before = self.sought.clone();
        page::filter(ui, view.set, place, (words.say(FILTER_HINT), words.say(FILTER_FILES)), &mut self.sought);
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
                // Its files are under a name of their own only when others are over them.
                if self.changed.is_empty() || rows.section(words.say(THIS_FOLDER), 0) {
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

/// The same by a letter, as git says it.
pub fn letter(theme: &Theme, status: GitChangeStatus) -> Mark {
    use GitChangeStatus::{Added, Conflict, Copied, Deleted, Modified, Renamed, Untracked};
    let (letter, ink) = match status {
        Added => ('A', theme.success),
        Copied => ('C', theme.success),
        Untracked => ('U', theme.muted),
        Modified => ('M', theme.muted),
        Renamed => ('R', theme.muted),
        Deleted => ('D', theme.danger),
        Conflict => ('!', theme.danger),
    };
    Mark::Letter(letter, ink)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desk::Desk,
        link::Link,
        store::{News, Store},
    };
    use api::ThreadId;
    use std::time::{Duration, Instant};

    #[test]
    fn a_folder_that_opens_while_all_is_asked_again_is_read() {
        // Nothing says there where a core listens, so each question is refused.
        let folder = std::env::temp_dir().join(format!("boite-opened-{}", std::process::id()));
        let (link, store) = (Link::new(&Desk::plain(folder), || {}).unwrap(), Store::default());
        let asks = Asks { link: &link, store: &store, thread: ThreadId::new(), of: &Surface::Files };
        // The link says for ever that it finds no core: that news is no answer, and gives no more time.
        let late = Instant::now() + Duration::from_secs(60);
        let answer = || loop {
            if let News::Panel(heard) =
                link.news.recv_timeout(late.saturating_duration_since(Instant::now())).expect("an answer")
            {
                return heard.then;
            }
        };
        let mut files = Files::default();
        files.aim("notes/old", &asks);
        // A turn ended meanwhile, and what was on its way is not heard.
        (0..2).for_each(|_| drop(answer()));
        files.ask(&asks);
        (0..4).for_each(|_| answer()(&mut files, &asks));
        let read: Vec<_> = files.folders.iter().map(|(path, found)| (&**path, found.is_some())).collect();
        assert_eq!(read, [("", true), ("notes", true), ("notes/old", true)]);
    }
}
