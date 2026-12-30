//! A card over the box: what is asked, what goes with it, and the buttons that answer.

use super::{Body, body_room, permission::Choice, rows::Rows};
use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet},
    texts::{NONE, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme},
    words::Words,
};
use egui::{Color32, Rect, Vec2, pos2, text::LayoutJob, vec2};

/// Where its words begin.
const LEFT: f32 = 38.0;
/// The names of the facts have this much, and what they are is beside them where it has this much left.
const NAME: f32 = 190.0;
const VALUE: f32 = 150.0;
/// How much of a text shows.
const LETTERS: usize = 900;
/// How many of its lines show where nothing scrolls.
pub const FEW: usize = 8;

pub struct Card<'a> {
    set: &'a Setter<'a>,
    sheet: Sheet,
    width: f32,
    top: f32,
}

impl<'a> Card<'a> {
    pub fn new(set: &'a Setter<'a>, title: &str, width: f32) -> Self {
        let theme = set.theme;
        let mut sheet = Sheet::default();
        // The button that folds it is at the end of its first line.
        let title = set.text(title, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width - 80.0);
        sheet.fill(Rect::from_center_size(pos2(22.0, 26.0), Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
        let top = 14.0 + title.size().y + 8.0;
        sheet.text(pos2(LEFT, 14.0), title);
        Self { set, sheet, width, top }
    }

    /// Lines and buttons that go under others, with no title of their own.
    pub fn under(set: &'a Setter<'a>, width: f32) -> Self {
        Self { set, sheet: Sheet::default(), width, top: 0.0 }
    }

    /// Puts all that these facts say under its words, and `foot` below them. Past its share of the window what they say
    /// scrolls: the title and the buttons stay in view, and nothing is agreed to that could not be read.
    pub fn with(mut self, facts: Self, foot: &Sheet) -> (Sheet, Body) {
        let window = self.set.ctx.content_rect().height();
        let tall = body_room(window, self.top + foot.size.y).min(facts.sheet.size.y);
        let room = Rect::from_min_size(pos2(0.0, self.top), vec2(self.width - 4.0, tall));
        self.sheet.place(foot, vec2(0.0, room.bottom() + 4.0));
        (self.sheet, Body { sheet: facts.sheet, room })
    }

    /// One of the things that go is in ink, and what is said of them is not.
    pub fn line(&mut self, text: &str, goes: bool) {
        let theme = self.set.theme;
        let (size, ink) = if goes { (TEXT_BODY, theme.foreground) } else { (TEXT_META, theme.muted) };
        let line = self.set.text(text, Theme::text(Face::Text, size, ink), self.width - LEFT - 14.0);
        let below = self.top + line.size().y + 5.0;
        self.sheet.text(pos2(LEFT, self.top), line);
        self.top = below;
    }

    /// What something is, beside its name.
    pub fn fact(&mut self, name: &str, is: &str) {
        self.becomes(name, None, is);
    }

    /// The same of what changes: what it was first, when it was there.
    pub fn becomes(&mut self, name: &str, was: Option<&str>, is: &str) {
        let theme = self.set.theme;
        let wide = self.width - LEFT - 14.0;
        let is_beside = wide - NAME - 10.0 >= VALUE;
        let ink = |ink| Theme::text(Face::Text, TEXT_BODY, ink);
        let mut value = LayoutJob::default();
        if let Some(was) = was {
            value.append(was, 0.0, ink(theme.muted));
            value.append(arrow(was, is), 0.0, ink(theme.subtle));
        }
        value.append(is, 0.0, ink(theme.foreground));
        value.wrap.max_width = if is_beside { wide - NAME - 10.0 } else { wide };
        let value = self.set.job(value);
        let room = if is_beside { NAME } else { wide };
        let name = self.set.text(name, Theme::text(Face::Text, TEXT_META, theme.muted), room);
        let (tall, value_tall) = (name.size().y, value.size().y);
        self.sheet.text(pos2(LEFT, self.top + 1.0), name);
        if is_beside {
            self.sheet.text(pos2(LEFT + NAME + 10.0, self.top), value);
            self.top += tall.max(value_tall).max(20.0) + 4.0;
        } else {
            self.sheet.text(pos2(LEFT, self.top + tall + 2.0), value);
            self.top += tall + value_tall + 8.0;
        }
    }

    /// What else the person must know, on a ground of its own.
    pub fn note(&mut self, text: &str) {
        let theme = self.set.theme;
        let wide = self.width - LEFT - 14.0;
        let note = self.set.text(text, Theme::text(Face::Text, TEXT_META, theme.muted), wide - 24.0);
        let ground = Rect::from_min_size(pos2(LEFT, self.top + 4.0), vec2(wide, note.size().y + 14.0));
        self.sheet.fill(ground, RADIUS_SM, theme.live_soft, Color32::TRANSPARENT);
        self.sheet.text(ground.min + vec2(12.0, 7.0), note);
        self.top = ground.bottom() + 4.0;
    }

    /// Its buttons, from the right.
    pub fn foot<const N: usize>(mut self, ways: [Option<(Text, Look, Order)>; N]) -> Sheet {
        let plain = |(name, look, order)| Choice::plain(self.set.words.say(name), look, order);
        let rows = Rows::of(self.set, ways.into_iter().flatten().rev().map(plain), self.width - 28.0);
        let foot = self.top + 49.0 + rows.more();
        rows.put(&mut self.sheet, self.width - 14.0, self.top + 23.0);
        let line = Rect::from_min_size(pos2(14.0, foot), vec2(self.width - 28.0, 1.0));
        self.sheet.fill(line, 0, self.set.theme.border, Color32::TRANSPARENT);
        self.sheet
    }
}

/// What stands between two values: on a line of its own when one of them has several.
pub fn arrow(was: &str, is: &str) -> &'static str {
    if was.contains('\n') || is.contains('\n') { "\n→\n" } else { " → " }
}

/// The first letters of a text and at most so many of its lines, with how many letters there are after them.
pub fn short(words: &Words, text: String, lines: usize) -> String {
    let letters = text.char_indices().nth(LETTERS).map(|(end, _)| end);
    let line = text.match_indices('\n').nth(lines - 1).map(|(end, _)| end);
    let cut = letters.into_iter().chain(line).min();
    // What ends the last line is none of what comes after it.
    match cut.map(|end| (end, text[end..].strip_prefix('\n').unwrap_or(&text[end..]))) {
        _ if text.is_empty() => words.say(NONE).into(),
        Some((end, "")) => text[..end].into(),
        Some((end, rest)) => {
            let more = Text("and {} more characters", "et {} caractères de plus");
            format!("{}\n{}", &text[..end], words.fill(more, rest.chars().count()))
        }
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_says_how_much_of_it_is_not_there() {
        for (text, wanted) in [
            ("one\ntwo", "one\ntwo"),
            ("one\ntwo\n", "one\ntwo"),
            ("one\ntwo\nthree", "one\ntwo\nand 5 more characters"),
            ("", "None"),
        ] {
            assert_eq!(short(Words::of("en"), text.into(), 2), wanted);
        }
    }
}
