//! What changed in one file: its lines, with those around each change and how many are hidden between two of them.

use super::{
    Side,
    script::{Step, steps},
};
use crate::{
    theme::Theme,
    tint::{self, Spans},
};
use api::git::GitDiff;
use egui::{TextFormat, text::LayoutJob};
use std::ops::Range;

/// How many unchanged lines stay on each side of a change.
const AROUND: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// One of the two texts, by its place in it. One that did not change is read from the new one.
    Code { side: Option<Side>, old: u32, new: u32 },
    /// So many that did not change.
    Hidden(u32),
}

/// The two texts, and their lines when the white space counts and when it does not. Read away from the window.
#[derive(Default)]
pub struct Change {
    texts: [String; 2],
    starts: [Vec<u32>; 2],
    /// The parts that have a colour.
    spans: [Spans; 2],
    pub plain: Vec<Line>,
    pub loose: Vec<Line>,
    /// How many came, and how many went.
    pub count: (usize, usize),
}

impl Change {
    pub fn of(diff: GitDiff) -> Self {
        let mut change = Self::between(diff.old_text.unwrap_or_default(), diff.new_text.unwrap_or_default());
        let paths = [diff.old_path.as_ref().unwrap_or(&diff.path), &diff.path];
        change.spans = [0, 1].map(|side| tint::read(&change.texts[side], paths[side]));
        change
    }

    pub fn between(old: String, new: String) -> Self {
        let texts = [old, new];
        let starts = [starts(&texts[0]), starts(&texts[1])];
        let mut change = Self { texts, starts, ..Self::default() };
        let [old, new] = [0, 1].map(|side| change.lines(side));
        let plain = around(&steps(&old, &new));
        let [old, new] = [old, new].map(|lines| lines.into_iter().map(squeezed).collect::<Vec<_>>());
        let loose = around(&steps(&old, &new));
        let count =
            |side| plain.iter().filter(move |line| matches!(line, Line::Code { side: Some(one), .. } if *one == side));
        change.count = (count(Side::Come).count(), count(Side::Gone).count());
        (change.plain, change.loose) = (plain, loose);
        change
    }

    fn lines(&self, side: usize) -> Vec<&str> {
        (0..self.starts[side].len() - 1).map(|nth| self.line(side, nth as u32)).collect()
    }

    /// A line of the old text or of the new one, without what ends it.
    fn line(&self, side: usize, nth: u32) -> &str {
        let range = &self.starts[side][nth as usize..nth as usize + 2];
        let line = &self.texts[side][range[0] as usize..range[1] as usize];
        line.strip_suffix('\n').unwrap_or(line)
    }

    /// What a line says, and its number in the file.
    pub fn read(&self, side: Option<Side>, (old, new): (u32, u32)) -> (&str, u32) {
        let (at, nth) = if side == Some(Side::Gone) { (0, old) } else { (1, new) };
        let line = self.line(at, nth);
        (line.strip_suffix('\r').unwrap_or(line), nth + 1)
    }

    /// Adds the start of a line, as long as this, in its colours.
    pub fn ink(
        &self,
        job: &mut LayoutJob,
        theme: &Theme,
        line: (Option<Side>, u32, u32),
        long: usize,
        format: &TextFormat,
    ) {
        let (side, old, new) = line;
        let (at, nth) = if side == Some(Side::Gone) { (0, old) } else { (1, new) };
        let from = self.starts[at][nth as usize] as usize;
        tint::add(job, theme, (&self.texts[at], &self.spans[at]), from..from + long, format);
    }

    /// Whether the two texts differ, even where no line shows it.
    pub fn is_any(&self) -> bool {
        self.texts[0] != self.texts[1]
    }

    /// Where the first change is in the new text, by the number of its line.
    pub fn first(&self) -> Option<u32> {
        self.plain.iter().find_map(|line| match line {
            Line::Code { side: Some(_), new, .. } => Some(new + 1),
            _ => None,
        })
    }

    /// How many lines the longer of the two texts has.
    pub fn tall(&self) -> usize {
        self.starts.iter().map(|starts| starts.len() - 1).max().unwrap_or_default()
    }
}

/// Where each line starts, then where the last one ends. One that ends a text is no empty line of its own.
fn starts(text: &str) -> Vec<u32> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(at, _)| at as u32 + 1));
    if starts.last() != Some(&(text.len() as u32)) {
        starts.push(text.len() as u32);
    }
    starts
}

fn squeezed(line: &str) -> String {
    line.chars().filter(|sign| !sign.is_whitespace()).collect()
}

/// The lines that show: those that changed, and some on each side.
fn around(steps: &[Step]) -> Vec<Line> {
    let mut lines = Vec::new();
    let (mut old, mut new, mut at) = (0, 0, 0);
    let same = |lines: &mut Vec<Line>, run: Range<usize>, (old, new): (&mut u32, &mut u32)| {
        for _ in run {
            lines.push(Line::Code { side: None, old: *old, new: *new });
            (*old, *new) = (*old + 1, *new + 1);
        }
    };
    for run in steps.chunk_by(|one, next| (*one == Step::Same) == (*next == Step::Same)) {
        let (first, last) = (at == 0, at + run.len() == steps.len());
        at += run.len();
        if run[0] != Step::Same {
            for step in run {
                let side = if *step == Step::Gone { Side::Gone } else { Side::Come };
                lines.push(Line::Code { side: Some(side), old, new });
                (old, new) = if side == Side::Gone { (old + 1, new) } else { (old, new + 1) };
            }
            continue;
        }
        if first && last {
            return Vec::new();
        }
        let (before, after) = (if first { 0 } else { AROUND }, if last { 0 } else { AROUND });
        let hidden = run.len().saturating_sub(before + after);
        if hidden == 0 {
            same(&mut lines, 0..run.len(), (&mut old, &mut new));
            continue;
        }
        same(&mut lines, 0..before, (&mut old, &mut new));
        lines.push(Line::Hidden(hidden as u32));
        (old, new) = (old + hidden as u32, new + hidden as u32);
        same(&mut lines, 0..after, (&mut old, &mut new));
    }
    lines
}

/// The lines set side by side: one that did not change on both, and each run that went in front of the one that came.
/// The longer of the two leaves the other side empty.
pub fn pairs(lines: &[Line]) -> Vec<[Option<u32>; 2]> {
    let mut pairs = Vec::with_capacity(lines.len());
    let side = |at: usize| match lines.get(at) {
        Some(Line::Code { side, .. }) => *side,
        _ => None,
    };
    let mut at = 0;
    while at < lines.len() {
        if side(at).is_none() {
            pairs.push([Some(at as u32); 2]);
            at += 1;
            continue;
        }
        let gone = (at..).take_while(|at| side(*at) == Some(Side::Gone)).count();
        let come = (at + gone..).take_while(|at| side(*at) == Some(Side::Come)).count();
        let nth = |from: usize, most: usize, nth: usize| (nth < most).then(|| (from + nth) as u32);
        pairs.extend((0..gone.max(come)).map(|row| [nth(at, gone, row), nth(at + gone, come, row)]));
        at += gone + come;
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(change: &Change, lines: &[Line]) -> Vec<String> {
        let say = |line: &Line| match *line {
            Line::Hidden(count) => format!("{count} hidden"),
            Line::Code { side, old, new } => {
                let (text, number) = change.read(side, (old, new));
                let sign = side.map_or(' ', |side| if side == Side::Gone { '-' } else { '+' });
                format!("{number}{sign}{text}")
            }
        };
        lines.iter().map(say).collect()
    }

    #[test]
    fn a_change_shows_some_lines_around_it() {
        let old: String = (1..=12).map(|nth| format!("line {nth}\n")).collect();
        let new = old.replace("line 6\n", "line six\nand a half\n");
        let change = Change::between(old, new);
        let shown = said(&change, &change.plain);
        let head = ["2 hidden", "3 line 3", "4 line 4", "5 line 5", "6-line 6", "6+line six", "7+and a half"];
        assert_eq!(shown[..7], head);
        assert_eq!(shown[7..], ["8 line 7", "9 line 8", "10 line 9", "3 hidden"]);
        assert_eq!((change.count, change.first()), ((2, 1), Some(6)));
        let beside: Vec<_> = pairs(&change.plain)[4..6].to_vec();
        assert_eq!(beside, [[Some(4), Some(5)], [None, Some(6)]], "what came stands in front of what went");
    }

    #[test]
    fn white_space_counts_or_not() {
        let change = Change::between("if a {\n  b\n}\n".into(), "if a {\n    b\n}\r\n".into());
        assert_eq!(change.loose, []);
        assert_eq!(change.count, (2, 2));
        assert!(change.is_any());
        let new = Change::between(String::new(), "one\ntwo".into());
        assert_eq!(said(&new, &new.plain), ["1+one", "2+two"]);
    }
}
