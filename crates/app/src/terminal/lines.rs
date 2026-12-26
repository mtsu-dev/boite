//! What to draw of the lines of a shell: the letter of each cell, its ink and its ground.

use super::{
    colours,
    glyphs::Cell,
    live::{Live, sign},
};
use crate::theme::Theme;
use alacritty_terminal::{
    grid::{Dimensions, Indexed},
    index::{Column, Direction, Line, Point},
    term::{
        cell::{Cell as Letter, Flags},
        color::Colors,
        search::{Match, RegexIter, RegexSearch},
    },
    vte::ansi::{Color, NamedColor},
};
use egui::Color32;
use std::ops::RangeInclusive;
use unicode_normalization::char::compose;

/// What the lines on screen are drawn from: as long as it is the same, so are they.
#[derive(PartialEq)]
pub struct Drawn {
    pub version: u64,
    /// The cell under a block, while it shows.
    pub block: Option<Point>,
    pub link: Option<Match>,
    pub found: Vec<Match>,
    pub near: Option<Match>,
}

/// What a search finds in these lines, up to so many.
pub fn found(live: &Live, search: &mut RegexSearch, lines: RangeInclusive<Line>, most: usize) -> Vec<Match> {
    let (from, to) = (Point::new(*lines.start(), Column(0)), Point::new(*lines.end(), live.screen.last_column()));
    RegexIter::new(from, to, Direction::Right, &live.screen, search).take(most).collect()
}

/// What it finds in those in view.
pub fn seen(live: &Live, search: &mut RegexSearch) -> Vec<Match> {
    let first = -(live.screen.grid().display_offset() as i32);
    found(live, search, Line(first)..=Line(first + live.size().1 as i32 - 1), 1000)
}

/// What to draw of each line in view.
pub fn lines(live: &Live, theme: &Theme, drawn: &Drawn) -> Vec<Vec<Cell>> {
    let content = live.screen.renderable_content();
    let mut lines = vec![Vec::new(); live.size().1];
    let (offset, colors, selection) = (content.display_offset as i32, content.colors, content.selection);
    for cell in content.display_iter {
        let mut flags = cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let selected = selection.is_some_and(|selection| selection.contains(cell.point));
        let (ink, ground) = inks(theme, colors, &cell, drawn, selected);
        if drawn.link.as_ref().is_some_and(|link| link.contains(&cell.point)) {
            flags |= Flags::UNDERLINE;
        }
        let hidden = flags.contains(Flags::HIDDEN) || matches!(cell.c, '\t' | ' ');
        let ruled = flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
        if hidden && ground == Color32::TRANSPARENT && !ruled {
            continue;
        }
        let rule = cell.underline_color().map_or(ink, |rule| colours::resolve(theme, colors, rule, Flags::empty()));
        let letter = if hidden { ' ' } else { cell.c };
        let one = Cell { column: cell.point.column.0, sign: letter, ink, ground, flags, rule };
        let line = &mut lines[(cell.point.line.0 + offset) as usize];
        line.push(one);
        for accent in cell.zerowidth().unwrap_or_default().iter().filter(|_| !hidden && sign(cell.cell).is_none()) {
            // The fonts have the letter with its accent, better placed than the two drawn over each other.
            match line.last_mut().map(|last| (compose(last.sign, *accent), last)) {
                Some((Some(whole), last)) => last.sign = whole,
                _ => line.push(Cell { sign: *accent, ground: Color32::TRANSPARENT, ..one }),
            }
        }
    }
    lines
}

/// The ink of a cell and its ground, which is see-through where there is none.
fn inks(theme: &Theme, colors: &Colors, cell: &Indexed<&Letter>, drawn: &Drawn, selected: bool) -> (Color32, Color32) {
    let ground = colours::ground(theme);
    let solid = |under: Color32| {
        if under == Color32::TRANSPARENT { ground } else { under }
    };
    let mut ink = colours::resolve(theme, colors, cell.fg, cell.flags);
    let mut under = match cell.bg {
        Color::Named(NamedColor::Background) => Color32::TRANSPARENT,
        color => colours::resolve(theme, colors, color, Flags::empty()),
    };
    if cell.flags.contains(Flags::INVERSE) {
        (ink, under) = (solid(under), ink);
    }
    if cell.flags.contains(Flags::DIM) {
        ink = ink.lerp_to_gamma(solid(under), 0.5);
    }
    if drawn.near.as_ref().is_some_and(|near| near.contains(&cell.point)) {
        (ink, under) = (theme.accent_ink, theme.accent);
    } else if drawn.found.iter().any(|found| found.contains(&cell.point)) {
        under = solid(under).lerp_to_gamma(colours::of(theme, NamedColor::Yellow as usize), 0.35);
    }
    if selected {
        under = solid(under).blend(theme.selection);
    }
    if drawn.block == Some(cell.point) { (ground, theme.foreground) } else { (ink, under) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Context;

    #[test]
    fn an_accent_is_drawn_with_its_letter() {
        let theme = Theme::of(&Context::default());
        let nothing = Drawn { version: 0, block: None, link: None, found: Vec::new(), near: None };
        // An arrow over a letter is in no font as one: the two are drawn over each other.
        for (printed, drawn) in
            [("e\u{301}te\u{301}", "\u{e9}t\u{e9}"), ("u\u{308}\u{304}", "\u{1d6}"), ("x\u{20d7}", "x\u{20d7}")]
        {
            let mut live = Live::new(20, 1);
            live.parser.advance(&mut live.screen, printed.as_bytes());
            let signs = lines(&live, &theme, &nothing)[0].iter().map(|cell| cell.sign).collect::<String>();
            assert_eq!(signs, drawn);
        }
    }
}
