//! Where letters are in a text that is laid out. egui counts from the first row each time it is asked, which adds up to a
//! wait for a long text with thousands of links, or of words that are looked for.

use egui::{Galley, Rect};
use std::ops::Range;

pub struct Lines<'a> {
    galley: &'a Galley,
    /// The letter that each row begins with, counted from the first of the text.
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    pub fn of(galley: &'a Galley) -> Self {
        let mut next = 0;
        let starts = galley.rows.iter().map(|row| {
            let start = next;
            next += row.char_count_including_newline().0;
            start
        });
        Self { starts: starts.collect(), galley }
    }

    /// A box for each row that these letters are on.
    pub fn boxes(&self, letters: &Range<usize>) -> Vec<Rect> {
        let first = self.starts.partition_point(|start| *start <= letters.start).saturating_sub(1);
        let last = self.starts.partition_point(|start| *start < letters.end).max(first);
        let rows = self.galley.rows[first..last].iter().zip(&self.starts[first..last]);
        let boxes = rows.filter_map(|(row, start)| {
            let column = |letter: usize| letter.saturating_sub(*start).min(row.glyphs.len());
            let (from, to) = (column(letters.start), column(letters.end));
            let x = |column: usize| row.pos.x + row.x_offset(column.into());
            (from < to).then(|| Rect::from_x_y_ranges(x(from)..=x(to), row.min_y()..=row.max_y()))
        });
        boxes.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, FontId, text::CCursor};

    #[test]
    fn letters_are_where_egui_says() {
        let ctx = egui::Context::default();
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let text = "One and été\n\ntwo words that go on to the next row\nend";
            let galley = ui.painter().layout(text.into(), FontId::proportional(14.0), Color32::WHITE, 90.0);
            assert!(galley.rows.len() > 5, "{} rows", galley.rows.len());
            let (lines, count) = (Lines::of(&galley), text.chars().count());
            for (nth, letter) in text.chars().enumerate() {
                let of = |index: usize, prefer_next_row| {
                    galley.pos_from_cursor(CCursor { index: index.into(), prefer_next_row })
                };
                let boxes = lines.boxes(&(nth..nth + 1));
                if letter == '\n' {
                    assert!(boxes.is_empty(), "letter {nth}: {boxes:?}");
                } else {
                    assert_eq!(boxes, [Rect::from_min_max(of(nth, true).min, of(nth + 1, false).max)], "letter {nth}");
                }
            }
            let words = |from, to| lines.boxes(&(from..to)).len();
            let filled = galley.rows.iter().filter(|row| !row.glyphs.is_empty()).count();
            assert_eq!((words(0, 3), words(0, count), words(count, count + 9)), (1, filled, 0));
        });
        frame.textures_delta.clear();
    }
}
