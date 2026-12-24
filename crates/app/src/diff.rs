//! What changed between two texts: the lines that went and those that came, and how they are drawn.

use crate::{
    sheet::{Setter, Sheet},
    theme::{Face, TEXT_META, Theme},
};
use egui::{Color32, CornerRadius, Rect, pos2, text::LayoutJob, vec2};

pub const CODE: f32 = 13.0;
pub const LEADING: f32 = 21.0;
/// More pairs of lines than this are not compared one by one: what is between the ends all went, and all came.
const PAIRS: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Gone,
    Come,
}

/// The lines two texts do not share, in their order.
pub fn lines<'a>(old: &'a str, new: &'a str) -> Vec<(Side, &'a str)> {
    let (mut old, mut new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let same = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    (old, new) = (old.split_off(same), new.split_off(same));
    while !old.is_empty() && old.last() == new.last() {
        old.pop();
        new.pop();
    }
    let gone = |line: &&'a str| (Side::Gone, *line);
    let come = |line: &&'a str| (Side::Come, *line);
    if old.len() * new.len() > PAIRS {
        return old.iter().map(gone).chain(new.iter().map(come)).collect();
    }
    // How many lines the two share from a pair of places to their ends.
    let wide = new.len() + 1;
    let mut shared = vec![0_u32; (old.len() + 1) * wide];
    for a in (0..old.len()).rev() {
        for b in (0..new.len()).rev() {
            let (down, right) = (shared[(a + 1) * wide + b], shared[a * wide + b + 1]);
            shared[a * wide + b] = if old[a] == new[b] { shared[(a + 1) * wide + b + 1] + 1 } else { down.max(right) };
        }
    }
    let (mut a, mut b, mut changed) = (0, 0, Vec::new());
    while a < old.len() || b < new.len() {
        if a < old.len() && b < new.len() && old[a] == new[b] {
            (a, b) = (a + 1, b + 1);
        } else if b == new.len() || a < old.len() && shared[(a + 1) * wide + b] >= shared[a * wide + b + 1] {
            changed.push(gone(&old[a]));
            a += 1;
        } else {
            changed.push(come(&new[b]));
            b += 1;
        }
    }
    changed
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
pub fn sheet(set: &Setter, lines: &[(Side, &str)], width: f32, corner: u8) -> Sheet {
    let mut sheet = Sheet::default();
    let mut format = Theme::text(Face::Mono, CODE, set.theme.foreground);
    format.line_height = Some(LEADING);
    let runs: Vec<_> = lines.chunk_by(|(one, _), (next, _)| one == next).collect();
    for (number, run) in runs.iter().enumerate() {
        let (sign, wash) = match run[0].0 {
            Side::Gone => ('-', set.theme.gone),
            Side::Come => ('+', set.theme.come),
        };
        let text: Vec<_> = run.iter().map(|(_, line)| format!("{sign} {line}")).collect();
        let said = set.text(text.join("\n"), format.clone(), width - 22.0);
        let top = sheet.size.y;
        let (first, last) = (number == 0, number + 1 == runs.len());
        let round = |end: bool| if end { corner } else { 0 };
        let corners = CornerRadius { nw: round(first), ne: round(first), sw: round(last), se: round(last) };
        let ground = Rect::from_min_size(pos2(0.0, top), vec2(width, said.size().y));
        sheet.fill(ground, corners, wash, Color32::TRANSPARENT);
        sheet.text(ground.min + vec2(11.0, 0.0), said);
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
