//! What a surface adds to its page, one under the other.

use super::{Code, END, INSET, Item, LOW, OUTPUT, Row, Rows, TALL};
use crate::{
    app::Order,
    diff::CODE,
    markdown,
    panel::Wish,
    phone,
    sheet::{Look, Sheet, meta, whole},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{
    Align2, Color32, Rect, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

/// How tall the head of a file is.
const BANNER: f32 = 44.0;

impl Rows<'_> {
    /// A part of the surface that folds, with how many things it has. Says whether it is open.
    pub fn section(&mut self, name: &str, count: usize) -> bool {
        self.fold(name, count, false)
    }

    /// The same under a line that parts it from what is over it, with something else than a number after its name.
    pub fn part(&mut self, name: &str, said: &str) -> bool {
        let is_first = self.items.is_empty();
        let open = self.heads(name, said, false);
        let line = Rect::from_min_size(pos2(0.0, 6.0), vec2(self.wide, 1.0));
        if let Some(sheet) = self.items.last_mut().and_then(|item| item.sheet.as_mut()).filter(|_| !is_first) {
            sheet.fill(line, 0, self.set.theme.border, Color32::TRANSPARENT);
        }
        open
    }

    /// The same, whose first button is its own: the arrows go through it.
    pub fn pressed(&mut self, name: &str, mut sheet: Sheet) {
        sheet.first(whole());
        self.add(name, sheet.size.y, None, Some(sheet)).breaks = true;
    }

    /// Room for what the surface draws itself, that [`Page::place`](super::Page::place) finds by this name.
    pub fn room(&mut self, name: &str, tall: f32) {
        self.add(name, tall, None, Some(Sheet::default()));
    }

    /// The same, `closed` until a person opens it.
    pub fn fold(&mut self, name: &str, count: usize, closed: bool) -> bool {
        self.heads(name, &if count > 0 { count.to_string() } else { String::new() }, closed)
    }

    fn heads(&mut self, name: &str, said: &str, closed: bool) -> bool {
        let (set, theme) = (self.set, self.set.theme);
        let open = self.flipped.contains(name) == closed;
        let mut sheet = Sheet::default();
        let top = if self.items.is_empty() { 4.0 } else { 12.0 };
        let middle = top + 15.0;
        let flip = Order::Panel(Wish::Flip(name.into()));
        sheet.press(Rect::from_min_size(pos2(6.0, top), vec2(self.wide - 12.0, 30.0)), name, Look::Bare, flip);
        sheet.known(whole());
        let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
        sheet.mark(Align2::CENTER_CENTER, pos2(20.0, middle), set.icon(chevron, 16.0, theme.muted));
        let title = set.line(name, Theme::text(Face::Title, TEXT_META, theme.muted), self.wide - 80.0);
        let after = INSET + title.size().x + 7.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(INSET, middle), title);
        if !said.is_empty() {
            sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), meta(set, said, theme.muted));
        }
        sheet.size.y = top + 32.0;
        self.add(name, sheet.size.y, None, Some(sheet)).breaks = true;
        open
    }

    pub fn is_flipped(&self, key: &str) -> bool {
        self.flipped.contains(key)
    }

    pub fn row(&mut self, row: Row) {
        let tall = match (&row.own, row.banner) {
            (Some(own), _) => own.sheet.size.y,
            (None, true) => BANNER,
            (None, false) if row.under.is_empty() => {
                if phone::is_on(self.set.ctx) {
                    phone::BUTTON
                } else {
                    LOW
                }
            }
            (None, false) => TALL,
        };
        let name = if row.key.is_empty() { row.title.clone() } else { row.key.clone() };
        self.add(&name, tall, Some(row), None).breaks = true;
    }

    /// The lines of a file, under it.
    pub fn code(&mut self, name: &str, code: Code) {
        self.add(name, 0.0, None, None).code = Some(code);
    }

    /// Something that comes, in the room it may take.
    pub fn comes(&mut self, name: &str, tall: f32) {
        let mut sheet = Sheet::default();
        sheet.spin(pos2(self.wide / 2.0, 34.0));
        self.add(name, tall.max(68.0), None, Some(sheet));
    }

    /// What only this surface has.
    pub fn sheet(&mut self, sheet: Sheet) {
        self.add("", sheet.size.y, None, Some(sheet));
    }

    /// Nothing, this tall.
    pub fn gap(&mut self, tall: f32) {
        self.add("", tall, None, Some(Sheet::default()));
    }

    /// The same, that [`Page::reach`](super::Page::reach) finds by this name.
    pub fn named(&mut self, name: &str, sheet: Sheet) {
        self.add(name, sheet.size.y, None, Some(sheet));
    }

    fn add(&mut self, name: &str, tall: f32, row: Option<Row>, sheet: Option<Sheet>) -> &mut Item {
        let nth = self.names.entry(name.into()).or_default();
        *nth += 1;
        self.items.push_mut(Item { name: (name.into(), *nth), tall, row, sheet, code: None, breaks: false })
    }

    /// Something in the place of the rows there are none of, or under one of them.
    pub fn words(&mut self, text: &str, ink: Color32) {
        let mut sheet = Sheet::default();
        let format = Theme::text(Face::Text, TEXT_BODY, ink);
        sheet.text(pos2(16.0, 10.0), self.set.text(text, format, self.wide - 32.0));
        sheet.size.y += 8.0;
        self.sheet(sheet);
    }

    /// One of a few lines of text, close to each other.
    pub fn told(&mut self, text: &str) {
        let mut sheet = Sheet::default();
        let format = Theme::text(Face::Text, TEXT_BODY, self.set.theme.muted);
        sheet.text(pos2(16.0, 2.0), self.set.text(text, format, self.wide - 32.0));
        sheet.size.y += 5.0;
        self.sheet(sheet);
    }

    /// Why there is nothing under a heading.
    pub fn empty(&mut self, text: &str) {
        let mut sheet = Sheet::default();
        let format = Theme::text(Face::Text, TEXT_META, self.set.theme.muted);
        sheet.text(pos2(12.0, 4.0), self.set.text(text, format, self.wide - 24.0));
        sheet.size.y += 10.0;
        self.sheet(sheet);
    }

    /// Why a list that has room for much more is empty.
    pub fn blank(&mut self, text: &str) {
        let mut sheet = Sheet::default();
        let format = Theme::text(Face::Text, TEXT_META, self.set.theme.muted);
        sheet.text(pos2(28.0, 43.0), self.set.text(text, format, self.wide - 56.0));
        self.sheet(sheet);
    }

    /// What the card under it is.
    pub fn caption(&mut self, name: &str) {
        let mut sheet = Sheet::default();
        sheet.mark(Align2::LEFT_TOP, pos2(INSET, 8.0), meta(self.set, name, self.set.theme.muted));
        self.sheet(sheet);
    }

    /// The same under a row, by its name.
    pub fn note(&mut self, name: &str, text: &str) {
        self.none(text);
        self.items.iter_mut().last().into_iter().for_each(|item| item.name.0 = name.into());
    }

    /// What there is not, or why nothing can be shown.
    pub fn none(&mut self, text: &str) {
        self.words(text, self.set.theme.muted);
    }

    /// A text under a row, in a card: its first lines, and all of it as it was written once a person opened it. A short
    /// one is there whole.
    pub fn quote(&mut self, key: &str, name: &str, text: &str) {
        let (set, theme) = (self.set, self.set.theme);
        let width = self.wide - INSET - END - 24.0;
        let from = pos2(INSET + 12.0, 10.0);
        let mut job = LayoutJob::single_section(text.trim().into(), Theme::text(Face::Text, TEXT_BODY, theme.muted));
        job.wrap = TextWrapping { max_width: width, max_rows: 3, ..TextWrapping::default() };
        let glance = set.job(job);
        // The core cuts a long one itself, and gives the rest once it is opened.
        let is_cut = glance.elided || text.trim_end().ends_with("...") || text.trim_end().ends_with('\u{2026}');
        let (open, mut sheet) = (self.flipped.contains(key), Sheet::default());
        let said = if open || !is_cut {
            markdown::prose(set, text, width, theme.foreground, &mut Vec::new())
        } else {
            let mut said = Sheet::default();
            said.mark(Align2::LEFT_TOP, pos2(0.0, 0.0), glance);
            said
        };
        let fold = if open && is_cut { 26.0 } else { 0.0 };
        let card = Rect::from_min_size(pos2(INSET, 2.0), vec2(width + 24.0, said.size.y + 16.0 + fold));
        sheet.fill(card, RADIUS_MD, theme.surface_2, Color32::TRANSPARENT);
        if is_cut {
            let press = if open { card.with_min_y(card.bottom() - 30.0) } else { card };
            sheet.press(press, name, Look::Bare, Order::Panel(Wish::Flip(key.into())));
            if open {
                sheet.mark(Align2::CENTER_CENTER, press.center(), set.icon(icon::CHEVRON_UP, 14.0, theme.muted));
            }
        }
        sheet.place(&said, from.to_vec2());
        sheet.size.y = card.bottom() + 6.0;
        self.sheet(sheet);
    }

    /// The same in a row that has its own look, after its name and this wide.
    pub fn quoted(&self, key: &str, name: &str, text: &str, wide: f32) -> Sheet {
        let (set, theme, room) = (self.set, self.set.theme, wide - 18.0);
        let strong = Theme::text(Face::Title, TEXT_META, theme.muted);
        let mut job = LayoutJob::single_section(format!("{name} "), strong.clone());
        job.append(text.trim(), 0.0, Theme::text(Face::Text, TEXT_META, theme.subtle));
        job.wrap = TextWrapping { max_width: room, max_rows: 3, ..TextWrapping::default() };
        let glance = set.job(job);
        let is_cut = glance.elided || text.trim_end().ends_with("...") || text.trim_end().ends_with('\u{2026}');
        let is_open = is_cut && self.flipped.contains(key);
        let mut said = Sheet::default();
        if is_open {
            let name = set.line(name, strong, room);
            let top = name.size().y + 4.0;
            said.mark(Align2::LEFT_TOP, pos2(0.0, 0.0), name);
            said.place(&markdown::prose(set, text, room, theme.foreground, &mut Vec::new()), vec2(0.0, top));
        } else {
            said.mark(Align2::LEFT_TOP, pos2(0.0, 0.0), glance);
        }
        let card = Rect::from_min_size(pos2(0.0, 0.0), vec2(wide, said.size.y + if is_open { 38.0 } else { 12.0 }));
        let mut sheet = Sheet::default();
        sheet.fill(card, RADIUS_SM, theme.surface_2, Color32::TRANSPARENT);
        if is_cut {
            let press = if is_open { card.with_min_y(card.bottom() - 28.0) } else { card };
            sheet.press(press, name, Look::Bare, Order::Panel(Wish::Flip(key.into())));
            if is_open {
                sheet.mark(Align2::CENTER_CENTER, press.center(), set.icon(icon::CHEVRON_UP, 14.0, theme.muted));
            }
        } else {
            sheet.told(card, format!("{name} {}", text.trim()), false);
        }
        sheet.place(&said, vec2(9.0, 6.0));
        sheet.size = card.size();
        sheet
    }

    /// What the last lines of a program say.
    pub fn output(&mut self, text: &str) {
        let (theme, lines) = (self.set.theme, text.trim_end().lines().rev().take(OUTPUT).collect::<Vec<_>>());
        let last = lines.into_iter().rev().collect::<Vec<_>>().join("\n");
        let said = self.set.text(last, Theme::text(Face::Mono, CODE, theme.foreground), self.wide - INSET - END - 24.0);
        let mut sheet = Sheet::default();
        let size = vec2(self.wide - INSET - END, said.size().y + 16.0);
        sheet.fill(Rect::from_min_size(pos2(INSET, 2.0), size), RADIUS_MD, theme.surface_2, Color32::TRANSPARENT);
        sheet.text(pos2(INSET + 12.0, 10.0), said);
        sheet.size.y = size.y + 8.0;
        self.sheet(sheet);
    }

    pub fn wait(&mut self) {
        let mut sheet = Sheet::default();
        sheet.spin(pos2(self.wide / 2.0, 34.0));
        self.sheet(sheet);
    }

    /// Either why there is nothing to show, or that it is on its way.
    pub fn missing(&mut self, problem: Option<&String>) {
        match problem {
            Some(problem) => self.none(problem),
            None => self.wait(),
        }
    }
}
