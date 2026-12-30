//! The blocks of a text that are not paragraphs.

use super::{ITEM_GAP, Reader, is_inline, plain};
use crate::{
    app::Order,
    lit::Ends,
    phone,
    sheet::{Act, Setter, Sheet, meta},
    texts::COPY,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    tint::{Marked, language},
};
use egui::{Align2, Color32, Pos2, Rect, Vec2, pos2, vec2};
use pulldown_cmark::{Alignment, Event, Tag, TagEnd};
use std::rc::Rc;

const INDENT: f32 = 24.0;
/// How many rows of a large table are drawn or left out together.
const TOGETHER: usize = 50;

impl<'a, I: Iterator<Item = Event<'a>>> Reader<'a, '_, I> {
    pub(super) fn list(&mut self, first: Option<u64>, width: f32, lists: usize) -> Sheet {
        let mut sheet = Sheet::default();
        let mut number = first;
        // The box of the item that this list is in.
        let (ticked, follows) = (self.ticked.take(), std::mem::replace(&mut self.follows, true));
        while self.events.next_if(|event| matches!(event, Event::Start(Tag::Item))).is_some() {
            let item = self.blocks(width - INDENT - 4.0, lists + 1);
            let top = if sheet.size.y == 0.0 { 0.0 } else { sheet.size.y + ITEM_GAP };
            let middle = top + self.tier.leading() / 2.0;
            self.follows &= self.ticked == Some(true);
            let mut left = INDENT;
            if let Some(done) = self.ticked.take() {
                self.tick(&mut sheet, pos2(INDENT - 11.0, middle), done);
                left += 4.0;
            } else if let Some(number) = &mut number {
                let format = Theme::text(Face::Text, self.tier.size(), self.set.theme.muted);
                let mark = self.set.text(format!("{number}."), format, f32::INFINITY);
                sheet.mark(Align2::RIGHT_CENTER, pos2(INDENT - 4.5, middle), mark);
                *number += 1;
            } else {
                let dot = Rect::from_center_size(pos2(INDENT - 14.0, middle), Vec2::splat(5.0));
                let ink = self.set.theme.muted;
                sheet.fill(dot, 3, if lists == 0 { ink } else { Color32::TRANSPARENT }, ink);
            }
            sheet.place(&item, vec2(left, top));
        }
        self.events.next();
        (self.ticked, self.follows) = (ticked, follows);
        sheet
    }

    fn tick(&self, sheet: &mut Sheet, at: Pos2, done: bool) {
        let theme = self.set.theme;
        // A mark that is read: no control has these greys.
        let [ground, edge, mark] = theme.read_box();
        let (fill, edge) = if done { (mark, mark) } else { (ground, edge) };
        sheet.fill(Rect::from_center_size(at, Vec2::splat(13.0)), 3, fill, edge);
        if done {
            sheet.mark(Align2::CENTER_CENTER, at, self.set.icon(icon::CHECK, 11.0, ground));
        }
    }

    pub(super) fn quote(&mut self, width: f32) -> Sheet {
        let ink = std::mem::replace(&mut self.ink, self.set.theme.muted);
        let said = self.blocks(width - 24.0, 0);
        self.ink = ink;
        let width = self.filled(said.size.x + 24.0, width);
        let mut sheet = Sheet::default();
        let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, said.size.y + 16.0));
        sheet.fill(ground, RADIUS_MD, self.set.theme.surface_2, Color32::TRANSPARENT);
        sheet.place(&said, vec2(12.0, 8.0));
        sheet
    }

    /// The words of all that is up to the end of what holds them, on lines of their own.
    pub(super) fn flat(&mut self, width: f32) -> Sheet {
        let (mut depth, mut said) = (0, String::new());
        for event in self.events.by_ref() {
            match event {
                Event::End(_) if depth == 0 => break,
                Event::Start(_) => depth += 1,
                Event::End(_) => {
                    depth -= 1;
                    if !is_inline(&event) && !said.ends_with('\n') {
                        said.push('\n');
                    }
                }
                Event::Text(text) | Event::Code(text) => said.push_str(&text),
                Event::SoftBreak | Event::HardBreak => said.push('\n'),
                _ => {}
            }
        }
        plain(self.set, said.trim(), self.tier.size(), self.ink, width)
    }

    pub(super) fn code(&mut self, code: String, named: &str, width: f32) -> Sheet {
        let set = self.set;
        let mut format = Theme::text(Face::Mono, TEXT_META, set.theme.code_ink);
        format.line_height = Some(22.6);
        let named = named.split([' ', ',', '{']).next().filter(|named| !named.is_empty());
        // The button of a phone is always there. A first line that would go under it begins below.
        let (mut down, mut alone) = (0.0, 0.0);
        if phone::is_on(set.ctx) {
            let first = set.text(code.lines().next().unwrap_or_default(), format.clone(), f32::INFINITY).size().x;
            alone = 15.0 + first + meta(set, set.words.say(COPY), set.theme.muted).size().x + 26.0;
            if alone > width {
                (down, alone) = (24.0, 0.0);
            }
        }
        let mut said = Sheet::default();
        let place = pos2(15.0, 13.0 + down);
        let size =
            said.code(set, place, (code.clone(), Marked::default()), language("", named), (format, width - 30.0));
        let width = self.filled((size.x + 30.0).max(alone), width);
        let mut sheet = Sheet::default();
        let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, size.y + 26.0 + down));
        sheet.fill(ground, RADIUS_MD, set.theme.code, set.theme.border);
        sheet.place(&said, Vec2::ZERO);
        worded(set, &mut sheet, 21.0, [(set.words.say(COPY), Act::Does(Order::Copy(code)))]);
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
        // Rows are drawn by the group: of a table of thousands only those in sight are.
        let (mut whole, groups) = (Sheet::default(), rows.len() > 2 * TOGETHER);
        for (number, row) in rows.iter_mut().enumerate() {
            let height = row.iter().map(|cell| cell.size.y).fold(LINE, f32::max) + 12.0;
            let mut left = 0.0;
            let end = row.len().min(sides.len()).saturating_sub(1);
            for (column, cell) in row.iter_mut().enumerate().take(sides.len()) {
                if column < end {
                    cell.ends(Ends::Cell);
                }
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
            if groups && (number % TOGETHER == TOGETHER - 1 || number == last) {
                let mut group = std::mem::take(&mut sheet);
                group.size.y = std::mem::take(&mut top);
                let above = whole.size.y;
                whole.part(Rc::new(group), vec2(0.0, above));
            }
        }
        if groups {
            return whole;
        }
        sheet.size.y = top;
        sheet
    }
}

/// The buttons of a code or of a drawing, by their names, for who is over it.
pub(super) fn worded(
    set: &Setter,
    sheet: &mut Sheet,
    middle: f32,
    tools: impl IntoIterator<Item = (&'static str, Act)>,
) {
    let (mut aside, mut right) = (Sheet::default(), sheet.size.x - 9.0);
    for (name, act) in tools {
        right = aside.word(set, (right, middle), None, (name, name), act) - 4.0;
    }
    sheet.tools(set, Rect::from_min_size(Pos2::ZERO, sheet.size), aside);
}
