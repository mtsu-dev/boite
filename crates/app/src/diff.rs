//! What changed between two texts: the lines that went and those that came, and how they are drawn.

mod change;
mod laid;
mod script;
mod words;

pub use change::Change;
pub use laid::Laid;

use crate::{
    sheet::{Setter, Sheet},
    theme::{Face, TEXT_META, Theme},
    tint::language,
};
use egui::{Color32, CornerRadius, Rect, Vec2, pos2, text::LayoutJob, vec2};
use script::{Step, steps};
use serde::{Deserialize, Serialize};

pub const CODE: f32 = 13.0;
pub const LEADING: f32 = 21.0;
/// Under this, two columns of code are too narrow to read.
const COLUMNS: f32 = 560.0;

/// How a person reads the changes, in every file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ways {
    /// What went beside what came.
    pub split: bool,
    pub wrap: bool,
    /// White space does not count.
    pub ignore: bool,
}

impl Default for Ways {
    fn default() -> Self {
        Self { split: false, wrap: true, ignore: false }
    }
}

impl Ways {
    pub fn fits(width: f32) -> bool {
        width >= COLUMNS
    }

    /// The same in that room.
    pub fn within(self, width: f32) -> Self {
        Self { split: self.split && Self::fits(width), ..self }
    }

    const fn wraps(self) -> bool {
        self.wrap || self.split
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Gone,
    Come,
}

/// The lines two texts do not share, in their order.
pub fn lines<'a>(old: &'a str, new: &'a str) -> Vec<(Side, &'a str)> {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let (mut gone, mut come) = (old.iter(), new.iter());
    let changed = |step| match step {
        Step::Same => {
            gone.next();
            come.next();
            None
        }
        Step::Gone => gone.next().map(|line| (Side::Gone, *line)),
        Step::Come => come.next().map(|line| (Side::Come, *line)),
    };
    steps(&old, &new).into_iter().filter_map(changed).collect()
}

/// How many came, and how many went.
pub fn count(lines: &[(Side, &str)]) -> (usize, usize) {
    let come = lines.iter().filter(|(side, _)| *side == Side::Come).count();
    (come, lines.len() - come)
}

/// `+21 −9`, without what is none.
pub fn tally(set: &Setter, (come, gone): (usize, usize)) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    let said = [(come, '+', set.theme.success), (gone, '\u{2212}', set.theme.danger)];
    for (count, sign, ink) in said.into_iter().filter(|(count, ..)| *count > 0) {
        let before = if job.is_empty() { 0.0 } else { 6.0 };
        job.append(&format!("{sign}{count}"), before, Theme::text(Face::Text, TEXT_META, ink));
    }
    set.job(job)
}

/// Lines under each other, each on the ground of its side, with round corners at both ends.
pub fn sheet(set: &Setter, path: &str, lines: &[(Side, &str)], width: f32, corner: u8) -> Sheet {
    let mut sheet = Sheet::default();
    let runs: Vec<_> = lines.chunk_by(|(one, _), (next, _)| one == next).collect();
    for (number, run) in runs.iter().enumerate() {
        let side = run[0].0;
        let (sign, wash) = match side {
            Side::Gone => ("- ", set.theme.gone),
            Side::Come => ("+ ", set.theme.come),
        };
        // What came in the place of each line that went, and the words that are not in both.
        let other = match side {
            Side::Gone => runs.get(number + 1),
            Side::Come => number.checked_sub(1).map(|before| &runs[before]),
        };
        let (mut text, mut marks) = (String::new(), Vec::new());
        for (nth, (_, line)) in run.iter().enumerate() {
            text += if nth == 0 { "" } else { "\n" };
            text += sign;
            let facing = other.and_then(|other| other.get(nth)).and_then(|(_, facing)| words::changed(line, facing));
            let own = facing.map(|[own, _]| own).unwrap_or_default();
            marks.extend(own.into_iter().map(|mark| mark.start + text.len()..mark.end + text.len()));
            text += line;
        }
        let (mut said, top) = (Sheet::default(), sheet.size.y);
        let marked = (marks, laid::ground(set.theme, Some(side)));
        let of = (laid::format(set), width - 22.0);
        let size = said.code(set, pos2(11.0, top), (text, marked), language(path, None), of);
        let (first, last) = (number == 0, number + 1 == runs.len());
        let round = |end: bool| if end { corner } else { 0 };
        let corners = CornerRadius { nw: round(first), ne: round(first), sw: round(last), se: round(last) };
        let ground = Rect::from_min_size(pos2(0.0, top), vec2(width, size.y));
        sheet.fill(ground, corners, wash, Color32::TRANSPARENT);
        sheet.place(&said, Vec2::ZERO);
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    use Side::{Come, Gone};

    #[test]
    fn a_diff_is_only_the_lines_that_differ() {
        assert_eq!(lines("a\nb\nc\nd", "a\nB\nc\nd"), [(Gone, "b"), (Come, "B")]);
        assert_eq!(lines("a\nb", "a\nx\nb"), [(Come, "x")]);
        assert_eq!(lines("a\na", "a"), [(Gone, "a")]);
        assert_eq!(lines("same", "same"), []);
        let far = lines("one\nb\nc\nd\nlast", "1\nb\nc\nd\n9");
        assert_eq!(far, [(Gone, "one"), (Come, "1"), (Gone, "last"), (Come, "9")], "what is between two changes stays");
        assert_eq!(count(&far), (2, 2));
    }
}
