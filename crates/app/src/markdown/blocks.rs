//! The blocks of a text that are not paragraphs.

use super::{ITEM_GAP, Reader};
use crate::{
    app::Order,
    sheet::{Act, Setter, Sheet},
    texts::COPY,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    tint::{Marked, language},
};
use egui::{Align2, Color32, Pos2, Rect, Vec2, pos2, vec2};
use pulldown_cmark::{Alignment, Event, Tag, TagEnd};

const INDENT: f32 = 24.0;

impl<'a, I: Iterator<Item = Event<'a>>> Reader<'a, '_, I> {
    pub(super) fn list(&mut self, first: Option<u64>, width: f32, lists: usize) -> Sheet {
        let mut sheet = Sheet::default();
        let mut number = first;
        // The box of the item that this list is in.
        let (ticked, follows) = (self.ticked.take(), std::mem::replace(&mut self.follows, true));
        while self.events.next_if(|event| matches!(event, Event::Start(Tag::Item))).is_some() {
            let item = self.blocks(width - INDENT, lists + 1);
            let top = if sheet.size.y == 0.0 { 0.0 } else { sheet.size.y + ITEM_GAP };
            let middle = top + self.tier.leading() / 2.0;
            self.follows &= self.ticked == Some(true);
            if let Some(done) = self.ticked.take() {
                self.tick(&mut sheet, pos2(INDENT - 14.0, middle), done);
            } else if let Some(number) = &mut number {
                let format = Theme::text(Face::Text, self.tier.size(), self.ink);
                let mark = self.set.text(format!("{number}."), format, f32::INFINITY);
                sheet.mark(Align2::RIGHT_CENTER, pos2(INDENT - 4.5, middle), mark);
                *number += 1;
            } else {
                let dot = Rect::from_center_size(pos2(INDENT - 14.0, middle), Vec2::splat(5.0));
                let fill = if lists == 0 { self.ink } else { Color32::TRANSPARENT };
                sheet.fill(dot, 3, fill, self.ink);
            }
            sheet.place(&item, vec2(INDENT, top));
        }
        self.events.next();
        (self.ticked, self.follows) = (ticked, follows);
        sheet
    }

    fn tick(&self, sheet: &mut Sheet, at: Pos2, done: bool) {
        let theme = self.set.theme;
        let (fill, edge) = if done { (theme.accent, theme.accent) } else { (Color32::TRANSPARENT, theme.edge) };
        sheet.fill(Rect::from_center_size(at, Vec2::splat(14.0)), 4, fill, edge);
        if done {
            sheet.mark(Align2::CENTER_CENTER, at, self.set.icon(icon::CHECK, 11.0, theme.accent_ink));
        }
    }

    pub(super) fn quote(&mut self, width: f32) -> Sheet {
        let ink = std::mem::replace(&mut self.ink, self.set.theme.muted);
        let said = self.blocks(width - 24.0, 0);
        self.ink = ink;
        let mut sheet = Sheet::default();
        let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, said.size.y + 16.0));
        sheet.fill(ground, RADIUS_MD, self.set.theme.surface_2, Color32::TRANSPARENT);
        sheet.place(&said, vec2(12.0, 8.0));
        sheet
    }

    pub(super) fn code(&self, code: String, named: &str, width: f32) -> Sheet {
        let set = self.set;
        let mut format = Theme::text(Face::Mono, TEXT_META, set.theme.code_ink);
        format.line_height = Some(TEXT_META * 1.6);
        let named = named.split([' ', ',', '{']).next().filter(|named| !named.is_empty());
        let mut said = Sheet::default();
        let place = pos2(15.0, 13.0);
        let size =
            said.code(set, place, (code.clone(), Marked::default()), language("", named), (format, width - 30.0));
        let mut sheet = Sheet::default();
        let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, size.y + 26.0));
        sheet.fill(ground, RADIUS_MD, set.theme.code, set.theme.border);
        sheet.place(&said, Vec2::ZERO);
        let copy = (icon::COPY, set.words.say(COPY), Act::Does(Order::Copy(code)));
        tools(set, &mut sheet, 20.0, [copy]);
        sheet
    }

    pub(super) fn table(&mut self, sides: &[Alignment], width: f32) -> Sheet {
        const LINE: f32 = 20.25;
        let theme = self.set.theme;
        let mut rows: Vec<Vec<Sheet>> = Vec::new();
        // A cell takes an even share of the width at most when all of them together do not fit.
        let most = (width / sides.len().max(1) as f32 - 20.0).max(60.0);
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
                Event::Start(Tag::TableCell) => {
                    let face = if rows.len() == 1 { Face::Title } else { Face::Text };
                    let cell = self.words(most, face, TEXT_META, LINE);
                    rows.last_mut().into_iter().for_each(|row| row.push(cell.clone()));
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        let before = |column: usize| if column == 0 { 0.0 } else { 10.0 };
        let mut widths = vec![0.0_f32; sides.len()];
        for row in &rows {
            for (column, cell) in row.iter().enumerate().take(sides.len()) {
                widths[column] = widths[column].max(cell.size.x + before(column) + 10.0);
            }
        }
        let (mut sheet, mut top, last) = (Sheet::default(), 0.0, rows.len().saturating_sub(1));
        for (number, row) in rows.iter().enumerate() {
            let height = row.iter().map(|cell| cell.size.y).fold(LINE, f32::max) + 12.0;
            let mut left = 0.0;
            for (column, cell) in row.iter().enumerate().take(sides.len()) {
                let room = widths[column] - cell.size.x - 10.0;
                let by = match sides[column] {
                    Alignment::Right => room,
                    Alignment::Center => before(column) + (room - before(column)) / 2.0,
                    Alignment::Left | Alignment::None => before(column),
                };
                sheet.place(cell, vec2(left + by, top + 6.0));
                left += widths[column];
            }
            top += height;
            if number < last {
                let line = Rect::from_min_size(pos2(0.0, top), vec2(left, 1.0));
                sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
                top += 1.0;
            }
        }
        // A little air, even when it ends the text.
        sheet.size.y = top + 12.0;
        sheet
    }
}

/// Small buttons at the right end of a block, for who is over it.
pub fn tools(set: &Setter, sheet: &mut Sheet, middle: f32, tools: impl IntoIterator<Item = (char, &'static str, Act)>) {
    let (mut aside, mut right) = (Sheet::default(), sheet.size.x - 22.0);
    for (mark, name, act) in tools {
        aside.tool(set, pos2(right, middle), mark, name, act);
        right -= 30.0;
    }
    sheet.aside(Rect::from_min_size(Pos2::ZERO, sheet.size), aside);
}
