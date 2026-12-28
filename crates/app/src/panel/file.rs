//! One file: what it says, which is changed where it is read, or the picture it is. What the window cannot show is
//! opened outside of it.

mod edit;
mod picture;
mod refused;
mod saving;
mod typed;

pub use edit::{SAVE, is_in_file, saves};
pub use picture::{FIT, percent};
pub use saving::Saving;
pub use typed::{Typed, bring};

use super::{Asks, Pane, files::split};
use crate::{
    app::{Order, View},
    diff::CODE,
    lit::{self, Ends},
    markdown,
    sheet::{Sheet, icon_button, meta},
    shown::{Source, brought},
    texts::{COPY_PATH, MENTION, OPEN, SAVE as SAVE_IT, Text},
    theme::{Face, Theme, icon},
};
use api::{
    Problem,
    files::{Content, FileContent, FileParams, Read},
};
use egui::{
    Color32, FontId, Galley, Label, Rect, RichText, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

const CUT_FILE: Text = Text(
    "This file was cut at its size limit: what follows is not the whole file.",
    "Ce fichier a été coupé à sa limite de taille : ce qui suit n'est pas le fichier entier.",
);
const NOT_UTF_8: Text = Text(
    "This file is not in UTF-8: it can only be read here.",
    "Ce fichier n'est pas en UTF-8 : il ne peut être que lu ici.",
);
const NOT_TEXT: Text = Text("Nothing here reads as text.", "Rien ici ne se lit comme du texte.");
const ARCHIVE: Text = Text(
    "A compressed file: save a copy to unpack it.",
    "Un fichier compressé : enregistrez-en une copie pour le décompresser.",
);
const SOURCE: Text = Text("Show the Markdown", "Afficher le Markdown");
const RENDERED: Text = Text("Show the rendered page", "Afficher le rendu");
const LINE: f32 = 20.0;
/// A head has no room for the name of a picture under this.
const NARROW: f32 = 464.0;

/// Where the bytes of a file are: on this disk when its machine is this computer, or else at an address of its core.
enum Origin {
    Disk(PathBuf),
    Core(String, Source),
}

impl Origin {
    async fn read(&self) -> io::Result<Vec<u8>> {
        match self {
            Self::Disk(path) => std::fs::read(path),
            Self::Core(core, source) => brought(core, source).await,
        }
    }
}

pub struct File {
    path: String,
    content: Option<Result<FileContent, String>>,
    /// Where its text has each of its lines.
    lines: Vec<std::ops::Range<usize>>,
    /// Laid out for this width, with these colours.
    prose: Option<(f32, u64, Sheet)>,
    seen: Seen,
    /// What is typed in it, once all of its text came.
    edit: Option<typed::Shared>,
    problem: Option<(Text, String)>,
    picture: picture::Picture,
    /// The line that whoever opened it named, lit, and whether it has yet to come in view.
    lit: Option<(usize, bool)>,
    /// What is typed, laid out with these colours once they are all known.
    laid: Option<((u64, usize), Arc<Galley>)>,
}

/// How a page of Markdown is shown.
#[derive(Clone, Copy, Default, PartialEq)]
enum Seen {
    #[default]
    Page,
    Source,
    Both,
}

const BESIDE: &str = "beside";
const SIDES: Text = Text("Markdown and page side by side", "Markdown et rendu côte à côte");

impl File {
    pub fn of(path: String) -> Self {
        Self {
            path,
            content: None,
            lines: Vec::new(),
            prose: None,
            seen: Seen::Page,
            edit: None,
            problem: None,
            picture: picture::Picture::default(),
            lit: None,
            laid: None,
        }
    }

    fn is_prose(&self) -> bool {
        let extension = self.path.rsplit('.').next().unwrap_or_default().to_lowercase();
        ["md", "markdown", "mdx"].contains(&&*extension)
    }

    /// Has the edit of this file meet what the file says now.
    fn meet(&mut self, edit: typed::Shared, now: Option<Result<String, Problem>>) {
        let mut open = edit.lock();
        let dirty = open.is_dirty();
        let Some(now) = now.or_else(|| dirty.then(|| Err(edit::unlike()))) else {
            drop(open);
            self.edit = None;
            return;
        };
        // One that cannot be read has nothing to change, unless something was typed in it.
        let there = now.is_ok() || dirty;
        if !(open.leaving.is_some() || dirty && now.as_ref().is_err_and(typed::is_blind)) {
            open.meet(now);
        }
        drop(open);
        self.edit = there.then_some(edit);
    }

    /// Its text to change, its page, or both beside each other.
    fn typed(&mut self, ui: &mut Ui, view: &View, edit: &typed::Shared, orders: &mut Vec<Order>) {
        let mut edit = edit.lock();
        self.notices(ui, view.set, Some(&mut edit), orders);
        let seen = if self.is_prose() { self.seen } else { Seen::Source };
        let (left, right) = ui.available_rect_before_wrap().split_left_right_at_fraction(0.5);
        let sides = [(Seen::Source, left), (Seen::Page, right)];
        for (side, half) in sides.into_iter().filter(|(side, _)| seen == Seen::Both || seen == *side) {
            let place = if seen == Seen::Both { half } else { left.union(right) };
            ui.scope_builder(UiBuilder::new().max_rect(place).id_salt(side == Seen::Page), |ui| {
                ui.set_clip_rect(place.intersect(ui.clip_rect()));
                if side == Seen::Page {
                    self.page(ui, view, &edit.text, orders);
                } else if self.editor(ui, view, &mut edit) {
                    self.prose = None;
                }
            });
        }
    }

    fn page(&mut self, ui: &mut Ui, view: &View, text: &str, orders: &mut Vec<Order>) {
        let (wide, worn) = (ui.available_width() - 32.0, view.set.theme.number());
        if self.prose.as_ref().is_none_or(|(width, was, _)| (*width, *was) != (wide, worn)) {
            let sheet = markdown::prose(view.set, text, wide, view.set.theme.foreground, &mut Vec::new());
            self.prose = Some((wide, worn, sheet));
        }
        let Some((.., sheet)) = &self.prose else { return };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let (id, place) = ui.allocate_space(sheet.size + vec2(32.0, 32.0));
            sheet.draw(ui, id, place.min + vec2(16.0, 12.0), orders);
        });
    }

    /// Where the lines have to be for the one that was asked for to be in the middle, once.
    fn aimed(&mut self, tall: f32) -> Option<f32> {
        let (line, waits) = self.lit.as_mut()?;
        std::mem::take(waits).then(|| ((*line as f32 - 0.5) * LINE - tall / 2.0).max(0.0))
    }

    /// The start of a file too long to be read whole, which is not changed here.
    fn cut(&mut self, ui: &mut Ui, theme: &Theme, text: &str) {
        let digits = self.lines.len().to_string().len();
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::both().auto_shrink(false);
        area = match self.aimed(ui.available_height()) {
            Some(top) => area.vertical_scroll_offset(top),
            None => area,
        };
        area.show_rows(ui, LINE, self.lines.len(), |ui, seen| {
            let own = ui.scope_id().with("line");
            let said = |ui: &Ui, number: usize| {
                let line = &text[self.lines[number].clone()];
                ui.painter().layout_no_wrap(line.into(), FontId::monospace(CODE), theme.foreground)
            };
            let mut from = None;
            for number in seen.clone() {
                let lit = self.lit.is_some_and(|(line, _)| line == number + 1);
                ui.horizontal(|ui| {
                    ui.set_height(LINE);
                    if lit {
                        let band = Rect::from_x_y_ranges(ui.clip_rect().x_range(), ui.max_rect().y_range());
                        ui.painter().rect_filled(band, 0, theme.selection);
                    }
                    let sign = RichText::new(format!(" {:>digits$} ", number + 1)).monospace().size(CODE);
                    let ink = if lit { theme.foreground } else { theme.faint };
                    ui.add(Label::new(sign.color(ink)).selectable(false));
                    let line = said(ui, number);
                    let at = ui.allocate_exact_size(line.size(), Sense::hover()).0.min;
                    from.get_or_insert(at - vec2(0.0, number as f32 * LINE));
                    lit::text(ui, own.with(number), at, (line, Ends::Line), ui.clip_rect().right());
                });
            }
            // A copy that goes over more than what is in view.
            if let Some((from, ends)) = from.zip(lit::reaches(ui)) {
                let all = 0..self.lines.len();
                let [first, last] = ends.map(|end| all.clone().find(|number| own.with(*number) == end));
                let over = first.unwrap_or(all.start)..last.map_or(all.end, |last| last + 1);
                for number in over.filter(|number| !seen.contains(number)) {
                    let at = from + vec2(0.0, number as f32 * LINE);
                    lit::read(ui, own.with(number), at, said(ui, number), Ends::Line);
                }
            }
        });
    }

    fn origin(&self, asks: &Asks) -> Option<Origin> {
        if !asks.store.afar {
            return Some(Origin::Disk(Path::new(&asks.store.thread(asks.thread)?.cwd).join(&self.path)));
        }
        let url = match &self.content.as_ref()?.as_ref().ok()?.content {
            Content::Text { url, .. } => url.clone()?,
            Content::Image(file) | Content::Video(file) | Content::Audio(file) | Content::Binary(file) => {
                file.url.clone()
            }
        };
        let end = asks.store.endpoint.as_ref()?;
        let host = if end.host.contains(':') { format!("[{}]", end.host) } else { end.host.clone() };
        Some(Origin::Core(format!("{host}:{}", end.port), Source::Address(url).by(asks.link)))
    }

    fn top(&mut self, ui: &mut Ui, view: &View, head: Rect, orders: &mut Vec<Order>) {
        let (set, words, theme, middle) = (view.set, view.set.words, view.set.theme, head.center().y);
        let folder = view.store.open.as_ref().and_then(|open| view.store.thread(open.thread)).map(|one| &one.cwd);
        let folder = folder.map(|folder| folder.replace('\\', "/")).unwrap_or_default();
        let slash = if folder.starts_with('/') { "" } else { "/" };
        let outside = Order::Visit(format!("file://{slash}{folder}/{}", self.path));
        let flip = |key: &str| Order::Panel(super::Wish::Flip(key.into()));
        let dirty = self.edit.as_ref().is_some_and(|edit| edit.lock().is_dirty());
        // One of another machine is not on this disk, whatever is at the same place here.
        let outside = (!view.store.afar).then(|| (icon::OUT, words.say(OPEN), outside, true));
        let mut acts: Vec<_> = outside.into_iter().collect();
        acts.extend([
            (icon::COPY, words.say(COPY_PATH), Order::Copy(self.path.clone()), true),
            (icon::AT, words.say(MENTION), Order::Mention(self.path.clone()), true),
            (icon::TAKE, words.say(edit::TAKEN), flip(edit::TAKE), true),
        ]);
        if self.edit.is_some() {
            acts.push((icon::SAVE, words.say(SAVE_IT), flip(SAVE), dirty));
        }
        if self.is_prose() {
            if self.seen != Seen::Both {
                acts.push((icon::COLUMNS, words.say(SIDES), flip(BESIDE), true));
            }
            let name = if self.seen == Seen::Page { words.say(SOURCE) } else { words.say(RENDERED) };
            acts.push((icon::FILE_TEXT, name, flip(""), true));
        }
        let mut right = head.right() + 16.0;
        for (mark, name, order, on) in acts {
            right -= 32.0;
            if icon_button(ui, set, pos2(right, middle), mark, 14.0, name, on) {
                orders.push(order);
            }
        }
        if self.picture.size.is_some() {
            self.picture.acts(ui, view, right, middle);
            right -= picture::ACTS;
        }
        let weight = self.content.as_ref().and_then(|content| Some(words.weight(content.as_ref().ok()?.bytes)));
        let pixels = self.picture.size.map(|size| format!("{} x {}", size.x, size.y));
        // The tab says its name already: in a narrow panel only the rest is here, in two lines.
        if let Some(pixels) = pixels.as_ref().filter(|_| head.width() < NARROW) {
            let painter = ui.painter().with_clip_rect(head.with_max_x(right - 16.0));
            for (line, by) in [(pixels, -9.0), (&weight.unwrap_or_default(), 9.0)] {
                let line = meta(set, line, theme.muted);
                painter.galley(pos2(head.left(), middle + by - line.size().y / 2.0), line, theme.muted);
            }
            return;
        }
        let (name, folder) = split(&self.path);
        let name = set.line(name, Theme::text(Face::Title, CODE, theme.foreground), right - head.left() - 24.0);
        let folder = [pixels.unwrap_or_default(), weight.unwrap_or_default(), folder.into()]
            .into_iter()
            .filter(|part| !part.is_empty());
        let folder = meta(set, folder.collect::<Vec<_>>().join("  "), theme.muted);
        let painter = ui.painter().with_clip_rect(head.with_max_x(right - 16.0));
        let mut after = head.left() + 10.0 + name.size().x;
        painter.galley(pos2(head.left(), middle - name.size().y / 2.0), name, theme.foreground);
        if dirty {
            let dot = ui.interact(
                Rect::from_center_size(pos2(after, middle), vec2(12.0, 24.0)),
                ui.scope_id().with("unsaved"),
                Sense::hover(),
            );
            painter.circle_filled(dot.rect.center(), 3.0, theme.live);
            dot.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.say(edit::UNSAVED)));
            dot.on_hover_text(words.say(edit::UNSAVED));
            after += 14.0;
        }
        painter.galley(pos2(after, middle - folder.size().y / 2.0), folder, theme.muted);
    }
}

impl Pane for File {
    fn ask(&mut self, asks: &Asks) {
        let params = FileParams { thread_id: asks.thread, path: self.path.clone() };
        let edit = asks.store.typed.of(asks.thread, &self.path);
        let saves = edit.lock().saves;
        let heard = asks.heard::<Self, _>(move |pane, content, asks| {
            // It was read before what is typed here was in it.
            if edit.lock().saves != saves {
                return;
            }
            pane.prose = None;
            pane.meet(edit, edit::whole(&content));
            if let Ok(FileContent { content: Content::Text { text, .. }, .. }) = &content {
                let start = text.as_ptr() as usize;
                let place = |line: &str| line.as_ptr() as usize - start;
                pane.lines = text.lines().map(|line| place(line)..place(line) + line.len()).collect();
            }
            pane.content = Some(content.map_err(|problem| problem.message));
            if let Some(Ok(FileContent { content: Content::Image(_), .. })) = &pane.content
                && let Some(from) = pane.origin(asks)
            {
                let read = move || async move { picture::read(from.read().await.ok()?) };
                asks.later::<Self, _, _>(read, |pane, found, _| pane.picture.came(found));
            }
        });
        asks.link.try_ask::<Read>(params, heard);
    }

    /// Its text is what has lines.
    fn aim(&mut self, line: &str, _: &Asks) {
        self.lit = line.parse().ok().map(|line| (line, true));
        if self.lit.is_some() && self.seen == Seen::Page {
            self.seen = Seen::Source;
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        self.seen = match (key, self.seen) {
            ("", Seen::Page) => Seen::Source,
            ("", _) => Seen::Page,
            (BESIDE, _) => Seen::Both,
            _ => return self.does(key, asks),
        };
        self.prose = None;
    }

    fn has_head(&self, _: &View) -> bool {
        true
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        self.top(ui, view, room, orders);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (words, theme) = (view.set.words, view.set.theme);
        let (body, edit) = (ui.max_rect(), self.edit.clone());
        let content = self.content.take();
        ui.scope_builder(UiBuilder::new().max_rect(body).id_salt(&self.path), |ui| match (&content, edit) {
            (_, Some(edit)) => self.typed(ui, view, &edit, orders),
            (None, None) => crate::sheet::spinner(ui, body.center_top() + vec2(0.0, 40.0), 5.0, theme.accent_text),
            (Some(Err(problem)), None) => {
                let folder = view.shown.thread().and_then(|thread| view.store.thread(thread));
                let folder = folder.map_or("", |thread| &*thread.cwd);
                say(ui, &refused::plain(words, problem, &self.path, folder), theme.muted);
            }
            (Some(Ok(file)), None) => {
                self.notices(ui, view.set, None, orders);
                match &file.content {
                    Content::Text { text, lossy, .. } => {
                        let tall = lines(ui, words.say(if *lossy { NOT_UTF_8 } else { CUT_FILE }), theme.live);
                        ui.add_space(tall + 18.0);
                        self.cut(ui, theme, text);
                    }
                    Content::Image(_) => self.picture.show(ui, view),
                    Content::Binary(_) if is_archive(&self.path) => say(ui, words.say(ARCHIVE), theme.muted),
                    Content::Video(_) | Content::Audio(_) | Content::Binary(_) => {
                        say(ui, words.say(NOT_TEXT), theme.muted);
                    }
                }
            }
        });
        self.content = content;
    }
}

fn is_archive(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    ["zip", "gz", "tgz", "bz2", "xz", "zst", "tar", "7z", "rar"].contains(&&*end)
}

fn say(ui: &Ui, text: &str, ink: Color32) {
    lines(ui, text, ink);
}

/// The same, and how tall it is.
fn lines(ui: &Ui, text: &str, ink: Color32) -> f32 {
    let at = ui.max_rect().min + vec2(16.0, 10.0);
    let wide = (ui.max_rect().width() - 32.0).max(0.0);
    let said = ui.painter().layout(text.into(), FontId::proportional(CODE + 1.0), ink, wide);
    let place = Rect::from_min_size(at, said.size());
    ui.painter().galley(at, said, ink);
    let said = ui.interact(place, ui.scope_id().with("said"), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    place.height()
}
