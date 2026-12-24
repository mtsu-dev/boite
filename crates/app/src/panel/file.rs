//! One file: what it says, or the picture it is. What the window cannot show is opened outside of it.

use super::{Asks, Pane, files::split};
use crate::{
    app::{Order, View},
    diff::CODE,
    markdown, pictures,
    sheet::{Sheet, icon_button, meta},
    texts::{COPY_PATH, MENTION, OPEN, Text},
    theme::{Face, Theme, icon},
};
use api::files::{Content, FileContent, FileParams, Read};
use egui::{
    Align2, Color32, ColorImage, FontId, Label, Rect, RichText, ScrollArea, TextWrapMode, TextureHandle,
    TextureOptions, Ui, UiBuilder, pos2, vec2,
};

const CUT_FILE: Text = Text(
    "This file was cut at its size limit: what follows is not the whole file.",
    "Ce fichier a été coupé à sa limite de taille : ce qui suit n'est pas le fichier entier.",
);
const NOT_TEXT: Text = Text("Nothing here reads as text.", "Rien ici ne se lit comme du texte.");
const SOURCE: Text = Text("Show the source", "Afficher le Markdown");
const RENDERED: Text = Text("Show it rendered", "Afficher le rendu");
const HEAD: f32 = 38.0;
const LARGEST: u32 = 2048;

pub struct File {
    path: String,
    content: Option<Result<FileContent, String>>,
    /// Where its text has each of its lines.
    lines: Vec<std::ops::Range<usize>>,
    /// Laid out for this width, on a dark ground or not.
    prose: Option<(f32, bool, Sheet)>,
    source: bool,
    picture: Option<ColorImage>,
    shown: Option<TextureHandle>,
}

impl File {
    pub fn of(path: String) -> Self {
        Self { path, content: None, lines: Vec::new(), prose: None, source: false, picture: None, shown: None }
    }

    fn is_prose(&self) -> bool {
        let extension = self.path.rsplit('.').next().unwrap_or_default().to_lowercase();
        ["md", "markdown", "mdx"].contains(&&*extension)
    }

    fn text(&mut self, ui: &mut Ui, view: &View, text: &str, orders: &mut Vec<Order>) {
        let theme = view.set.theme;
        if self.is_prose() && !self.source {
            let (wide, dark) = (ui.available_width() - 32.0, ui.visuals().dark_mode);
            if self.prose.as_ref().is_none_or(|(width, was, _)| (*width, *was) != (wide, dark)) {
                let sheet = markdown::prose(view.set, text, wide, theme.foreground, &mut Vec::new());
                self.prose = Some((wide, dark, sheet));
            }
            let Some((.., sheet)) = &self.prose else {
                return;
            };
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let (id, place) = ui.allocate_space(sheet.size + vec2(32.0, 32.0));
                sheet.draw(ui, id, place.min + vec2(16.0, 12.0), orders);
            });
            return;
        }
        let digits = self.lines.len().to_string().len();
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::both().auto_shrink(false).show_rows(ui, 20.0, self.lines.len(), |ui, seen| {
            for number in seen {
                ui.horizontal(|ui| {
                    ui.set_height(20.0);
                    let sign = RichText::new(format!(" {:>digits$} ", number + 1)).monospace().size(CODE);
                    ui.add(Label::new(sign.color(theme.faint)).selectable(false));
                    let line = RichText::new(&text[self.lines[number].clone()]).monospace().size(CODE);
                    ui.add(Label::new(line.color(theme.foreground)).wrap_mode(TextWrapMode::Extend));
                });
            }
        });
    }

    fn image(&mut self, ui: &Ui) {
        if let Some(picture) = self.picture.take() {
            self.shown = Some(ui.ctx().load_texture("file", picture, TextureOptions::LINEAR));
        }
        let Some(shown) = &self.shown else { return };
        let room = ui.max_rect().shrink(16.0);
        let size = shown.resolution_vec2();
        let size = size * (room.size() / size).min_elem().min(1.0);
        let place = Rect::from_center_size(room.center(), size);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(shown.id(), place, whole, Color32::WHITE);
    }
}

impl Pane for File {
    fn ask(&mut self, asks: &Asks) {
        let params = FileParams { thread_id: asks.thread, path: self.path.clone() };
        asks.ask::<Self, Read>(params, |pane, content, asks| {
            pane.prose = None;
            if let Ok(FileContent { content: Content::Text { text, .. }, .. }) = &content {
                let start = text.as_ptr() as usize;
                let place = |line: &str| line.as_ptr() as usize - start;
                pane.lines = text.lines().map(|line| place(line)..place(line) + line.len()).collect();
            }
            // The picture is on this machine, as its core is.
            let folder = asks.store.thread(asks.thread).map(|thread| thread.cwd.clone());
            if let (Ok(FileContent { content: Content::Image(_), .. }), Some(folder)) = (&content, folder) {
                let path = std::path::Path::new(&folder).join(&pane.path);
                asks.aside::<Self, _>(
                    move || pictures::read(&std::fs::read(path).ok()?, LARGEST),
                    |pane, picture, _| pane.picture = picture,
                );
            }
            pane.content = Some(content);
        });
    }

    fn flip(&mut self, _: &str, _: &Asks) {
        self.source = !self.source;
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let (head, body) = ui.max_rect().split_top_bottom_at_y(ui.max_rect().top() + HEAD);
        let middle = head.center().y;
        let folder = view.store.open.as_ref().and_then(|open| view.store.thread(open.thread)).map(|one| &one.cwd);
        let mut right = head.right() - 24.0;
        if icon_button(ui, set, pos2(right, middle), icon::OUT, 14.0, words.say(OPEN), true) {
            let folder = folder.map(|folder| folder.replace('\\', "/")).unwrap_or_default();
            let slash = if folder.starts_with('/') { "" } else { "/" };
            orders.push(Order::Visit(format!("file://{slash}{folder}/{}", self.path)));
        }
        for (mark, name, order) in [
            (icon::AT, words.say(MENTION), Order::Mention(self.path.clone())),
            (icon::COPY, words.say(COPY_PATH), Order::Copy(self.path.clone())),
        ] {
            right -= 32.0;
            if icon_button(ui, set, pos2(right, middle), mark, 14.0, name, true) {
                orders.push(order);
            }
        }
        if self.is_prose() {
            right -= 32.0;
            let name = if self.source { words.say(RENDERED) } else { words.say(SOURCE) };
            if icon_button(ui, set, pos2(right, middle), icon::FILE_TEXT, 14.0, name, true) {
                orders.push(Order::Panel(super::Wish::Flip(String::new())));
            }
        }
        let (name, folder) = split(&self.path);
        let name = set.line(name, Theme::text(Face::Title, CODE, theme.foreground), right - head.left() - 40.0);
        let weight = self.content.as_ref().and_then(|content| Some(words.weight(content.as_ref().ok()?.bytes)));
        let folder = [weight.unwrap_or_default(), folder.into()].into_iter().filter(|part| !part.is_empty());
        let folder = meta(set, folder.collect::<Vec<_>>().join("  "), theme.muted);
        let painter = ui.painter().with_clip_rect(head.with_max_x(right - 16.0));
        let after = head.left() + 26.0 + name.size().x;
        painter.galley(pos2(head.left() + 16.0, middle - name.size().y / 2.0), name, theme.foreground);
        painter.galley(pos2(after, middle - folder.size().y / 2.0), folder, theme.muted);
        let content = self.content.take();
        ui.scope_builder(UiBuilder::new().max_rect(body).id_salt(&self.path), |ui| match &content {
            None => crate::sheet::spinner(ui, body.center_top() + vec2(0.0, 40.0), 5.0, theme.accent_text),
            Some(Err(problem)) => say(ui, problem, theme.muted),
            Some(Ok(file)) => match &file.content {
                Content::Text { text, truncated, .. } => {
                    if *truncated {
                        say(ui, words.say(CUT_FILE), theme.live);
                        ui.add_space(34.0);
                    }
                    self.text(ui, view, text, orders);
                }
                Content::Image(_) => self.image(ui),
                Content::Video(_) | Content::Audio(_) | Content::Binary(_) => say(ui, words.say(NOT_TEXT), theme.muted),
            },
        });
        self.content = content;
    }
}

fn say(ui: &Ui, text: &str, ink: Color32) {
    let at = ui.max_rect().min + vec2(16.0, 10.0);
    ui.painter().text(at, Align2::LEFT_TOP, text, FontId::proportional(CODE + 1.0), ink);
}
