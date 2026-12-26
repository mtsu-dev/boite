//! What a surface adds to its page, one under the other.

use super::{Code, END, INSET, Item, LOW, OUTPUT, Row, Rows, TALL};
use crate::{
    app::Order,
    diff::CODE,
    markdown,
    panel::Wish,
    sheet::{Look, Sheet, meta},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{
    Align2, Color32, Rect, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

impl Rows<'_> {
    /// A part of the surface that folds, with how many things it has. Says whether it is open.
    pub fn section(&mut self, name: &str, count: usize) -> bool {
        self.fold(name, count, false)
    }

    /// The same, `closed` until a person opens it.
    pub fn fold(&mut self, name: &str, count: usize, closed: bool) -> bool {
        let (set, theme) = (self.set, self.set.theme);
        let open = self.flipped.contains(name) == closed;
        let mut sheet = Sheet::default();
        let top = if self.items.is_empty() { 4.0 } else { 12.0 };
        let middle = top + 15.0;
        let flip = Order::Panel(Wish::Flip(name.into()));
        sheet.press(Rect::from_min_size(pos2(6.0, top), vec2(self.wide - 12.0, 30.0)), name, Look::Bare, flip);
        let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
        sheet.mark(Align2::CENTER_CENTER, pos2(20.0, middle), set.icon(chevron, 13.0, theme.muted));
        let title = set.line(name, Theme::text(Face::Title, TEXT_META, theme.muted), self.wide - 80.0);
        let after = INSET + title.size().x + 7.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(INSET, middle), title);
        if count > 0 {
            sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), meta(set, count.to_string(), theme.suggestion));
        }
        sheet.size.y = top + 32.0;
        self.add(name, sheet.size.y, None, Some(sheet)).breaks = true;
        open
    }

    pub fn is_flipped(&self, key: &str) -> bool {
        self.flipped.contains(key)
    }

    pub fn row(&mut self, row: Row) {
        let tall = if row.under.is_empty() { LOW } else { TALL };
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

    /// The same under a row, by its name.
    pub fn note(&mut self, name: &str, text: &str) {
        self.none(text);
        self.items.iter_mut().last().into_iter().for_each(|item| item.name.0 = name.into());
    }

    /// What there is not, or why nothing can be shown.
    pub fn none(&mut self, text: &str) {
        self.words(text, self.set.theme.muted);
    }

    /// A text under a row, in a card: its first lines, and all of it as it was written once a person opened it.
    pub fn quote(&mut self, key: &str, name: &str, text: &str) {
        let (set, theme) = (self.set, self.set.theme);
        let open = self.flipped.contains(key);
        let width = self.wide - INSET - END - 24.0;
        let from = pos2(INSET + 12.0, 10.0);
        let (mut said, mut sheet) = (Sheet::default(), Sheet::default());
        if open {
            said = markdown::prose(set, text, width, theme.foreground, &mut Vec::new());
        } else {
            let mut job =
                LayoutJob::single_section(text.trim().into(), Theme::text(Face::Text, TEXT_BODY, theme.muted));
            job.wrap = TextWrapping { max_width: width, max_rows: 3, ..TextWrapping::default() };
            said.mark(Align2::LEFT_TOP, pos2(0.0, 0.0), set.job(job));
        }
        let fold = if open { 26.0 } else { 0.0 };
        let card = Rect::from_min_size(pos2(INSET, 2.0), vec2(width + 24.0, said.size.y + 16.0 + fold));
        sheet.fill(card, RADIUS_MD, theme.surface_2, Color32::TRANSPARENT);
        let press = if open { card.with_min_y(card.bottom() - 30.0) } else { card };
        sheet.press(press, name, Look::Bare, Order::Panel(Wish::Flip(key.into())));
        if open {
            sheet.mark(Align2::CENTER_CENTER, press.center(), set.icon(icon::CHEVRON_UP, 14.0, theme.muted));
        }
        sheet.place(&said, from.to_vec2());
        sheet.size.y = card.bottom() + 6.0;
        self.sheet(sheet);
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
