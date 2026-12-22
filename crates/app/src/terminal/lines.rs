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

/// What a search finds in the lines that are in view.
pub fn seen(live: &Live, search: &mut RegexSearch) -> Vec<Match> {
    let offset = live.screen.grid().display_offset() as i32;
    let from = Point::new(Line(-offset), Column(0));
    let to = Point::new(Line(live.size().1 as i32 - 1 - offset), live.screen.last_column());
    RegexIter::new(from, to, Direction::Right, &live.screen, search).take(1000).collect()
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
        let accents = cell.zerowidth().unwrap_or_default().iter().filter(|_| !hidden && sign(cell.cell).is_none());
        line.extend(accents.map(|accent| Cell { sign: *accent, ground: Color32::TRANSPARENT, ..one }));
    }
    lines
}

/// The ink of a cell and its ground, which is see-through where there is none.
fn inks(theme: &Theme, colors: &Colors, cell: &Indexed<&Letter>, drawn: &Drawn, selected: bool) -> (Color32, Color32) {
    let ground = colours::ground(theme);
    let solid = |under: Color32| if under == Color32::TRANSPARENT { ground } else { under };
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
