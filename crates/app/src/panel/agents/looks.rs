//! How one of the list looks: its logo in a frame with how it stands in the corner, its name over what it runs on, and at
//! its right how it ended, its time and its tokens, one under the other. What it waits for and what it gave follow.

use crate::{
    app::Order,
    crew::{self, Tone},
    panel::page::{Own, Rows, kept},
    sheet::{Look, Setter, Sheet, Sign, meta},
    theme::{Face, Ground, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::Time;
use egui::{Align2, Color32, Galley, Pos2, Rect, Shape, Vec2, pos2, vec2};
use std::sync::Arc;

/// From the side to the logo, and from what stands at the right to the other side.
const SIDE: f32 = 18.0;
const TOP: f32 = 9.0;
const LOGO: f32 = 30.0;
/// Where the words begin.
const LEFT: f32 = SIDE + LOGO + 10.0;
/// The middle of the first line, and from one line to the next.
const FIRST: f32 = 20.0;
const LINE: f32 = 25.0;
/// The least of the line under the title that is seen beside its chips.
const LEAST: f32 = 40.0;
/// From the middle of a line to its end.
const HALF: f32 = 10.0;
/// Between the words and the end of the row, and between two rows.
const UNDER: f32 = 9.0;
const BETWEEN: f32 = 2.0;
/// What the ground of a row leaves at both sides.
const AROUND: f32 = 8.0;

pub enum Span {
    Since(Time),
    Lasted(String),
}

/// What the first lines say.
pub struct Looks<'a> {
    /// Its agent. A workflow has none: its own sign is in the frame.
    pub sign: Option<Sign>,
    pub tone: Option<Tone>,
    pub title: &'a str,
    /// The model it runs on, or how far a workflow is.
    pub under: String,
    /// Words in a frame after that, each with the ground and the edge it has.
    pub chips: Vec<(String, Color32, Color32)>,
    /// How it ended or that it waits, and whether that is bad news.
    pub outcome: Option<(&'static str, bool)>,
    pub time: Option<Span>,
    pub tokens: Option<String>,
    /// How many tools the row has.
    pub tools: usize,
}

/// A row as it is made, from its top to its end.
pub struct Drawn<'a> {
    set: &'a Setter<'a>,
    wide: f32,
    sheet: Sheet,
    bottom: f32,
}

impl<'a> Drawn<'a> {
    pub fn new(set: &'a Setter<'a>, wide: f32, looks: Looks) -> Self {
        let (theme, mut sheet) = (set.theme, Sheet::default());
        let is_model = looks.sign.is_some();
        let logo = Rect::from_min_size(pos2(SIDE, TOP), Vec2::splat(LOGO));
        sheet.fill(logo, RADIUS_MD, theme.surface_2, theme.border);
        match looks.sign {
            Some(sign) => sheet.sign(logo.center(), sign),
            None => sheet.mark(Align2::CENTER_CENTER, logo.center(), set.icon(icon::TEAM, 16.0, theme.muted)),
        }
        if let Some(tone) = looks.tone {
            // A ring of the ground cuts it out of the frame.
            let corner = logo.max - vec2(4.0, 4.0);
            sheet.shape(Shape::circle_filled(corner, 6.0, theme.seen(set.ctx, Ground::Page, corner)));
            crew::tone(theme, &mut sheet, corner, tone);
        }

        let (right, mut lines, mut beside) = (wide - SIDE - kept(set, looks.tools), 0, 0.0_f32);
        let at = |line: usize| FIRST + line as f32 * LINE;
        let mut put = |sheet: &mut Sheet, line: usize, said: Arc<Galley>| {
            beside = beside.max(said.size().x);
            sheet.mark(Align2::RIGHT_CENTER, pos2(right, at(line)), said);
        };
        if let Some((said, is_bad)) = looks.outcome {
            let ink = if is_bad { theme.danger } else { theme.muted };
            put(&mut sheet, lines, set.line(said, Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY));
            lines += 1;
        }
        if let Some(Span::Lasted(time)) = &looks.time {
            put(&mut sheet, lines, meta(set, &**time, theme.muted));
            lines += 1;
        }
        let clock = match looks.time {
            Some(Span::Since(since)) => Some((since, lines)),
            Some(Span::Lasted(_)) | None => None,
        };
        lines += usize::from(clock.is_some());
        if let Some(tokens) = looks.tokens {
            put(&mut sheet, lines, meta(set, tokens, theme.muted));
            lines += 1;
        }
        if let Some((since, line)) = clock {
            beside = beside.max(crew::TIME);
            sheet.clock(set, Align2::RIGHT_CENTER, pos2(right, at(line)), since, false);
        }

        let room = right - beside - 10.0 - LEFT;
        let title = set.line(looks.title, Theme::text(Face::Title, TEXT_META, theme.foreground), room);
        sheet.mark(Align2::LEFT_CENTER, pos2(LEFT, FIRST), title);
        let chips = looks.chips.into_iter().map(|(said, fill, edge)| (meta(set, said, theme.muted), fill, edge));
        let chips: Vec<_> = chips.collect();
        // From the first one there is no room for, they are not drawn, and take none.
        let mut taken = 0.0;
        for (said, ..) in &chips {
            let with = taken + said.size().x + 18.0;
            if with > room - LEAST {
                break;
            }
            taken = with;
        }
        let (face, ink) = if is_model { (Face::Medium, theme.foreground) } else { (Face::Text, theme.muted) };
        let under = set.line(looks.under, Theme::text(face, TEXT_META, ink), (room - taken).max(LEAST));
        let mut from = LEFT + under.size().x + 6.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(LEFT, at(1)), under);
        for (said, fill, edge) in chips {
            let place = Rect::from_min_size(pos2(from, at(1) - HALF), vec2(said.size().x + 12.0, 2.0 * HALF));
            if place.right() > LEFT + room {
                break;
            }
            sheet.fill(place, RADIUS_SM, fill, edge);
            sheet.mark(Align2::CENTER_CENTER, place.center(), said);
            from = place.right() + 6.0;
        }
        Self { set, wide, sheet, bottom: at(lines.max(2) - 1) + HALF }
    }

    fn room(&self) -> f32 {
        self.wide - SIDE - LEFT
    }

    /// What it waits for, and since when.
    pub fn waits(&mut self, what: &str, since: Time) {
        let middle = self.bottom + 8.0 + HALF;
        let theme = self.set.theme;
        let said = self.set.line(what, Theme::text(Face::Text, TEXT_META, theme.muted), self.room() - crew::TIME);
        let after = LEFT + said.size().x + 4.0;
        self.sheet.mark(Align2::LEFT_CENTER, pos2(LEFT, middle), said);
        self.sheet.clock(self.set, Align2::LEFT_CENTER, pos2(after, middle), since, false);
        self.bottom = middle + HALF;
    }

    /// Something to know of it, such as why what it waited for did not wake it.
    pub fn note(&mut self, text: &str, ink: Color32) {
        let said = self.set.text(text, Theme::text(Face::Text, TEXT_META, ink), self.room());
        let top = self.bottom + 8.0;
        self.bottom = top + said.size().y;
        self.sheet.mark(Align2::LEFT_TOP, pos2(LEFT, top), said);
    }

    /// What it asks the person, which leads to where that is answered.
    pub fn asks(&mut self, what: &str, tip: &str, order: Option<Order>) {
        let theme = self.set.theme;
        let place = Rect::from_min_size(pos2(LEFT - 8.0, self.bottom + 5.0), vec2(self.room() + 8.0, 26.0));
        match order {
            Some(order) => {
                self.sheet.press(place, what, Look::Bare, order);
                self.sheet.hint(tip);
            }
            None => self.sheet.told(place, what, true),
        }
        let middle = place.center().y;
        crew::tone(theme, &mut self.sheet, pos2(LEFT + 4.0, middle), Tone::Waits);
        let said = self.set.line(what, Theme::text(Face::Text, TEXT_META, theme.foreground), self.room() - 20.0);
        self.sheet.mark(Align2::LEFT_CENTER, pos2(LEFT + 14.0, middle), said);
        self.bottom = place.bottom();
    }

    /// The start of what it gave, or why it failed, which opens where that is long.
    pub fn gave(&mut self, rows: &Rows, key: &str, name: &str, text: &str) {
        let card = rows.quoted(key, name, text, self.room());
        self.sheet.place(&card, vec2(LEFT, self.bottom + 8.0));
        self.bottom += 8.0 + card.size.y;
    }

    pub fn done(mut self) -> Own {
        let end = self.bottom + UNDER;
        let press = Rect::from_min_max(pos2(AROUND, 0.0), pos2(self.wide - AROUND, end));
        self.sheet.size = vec2(self.wide, end + BETWEEN);
        Own { sheet: self.sheet, press, tools: pos2(self.wide - SIDE, FIRST) }
    }
}

/// A button under a row, where its words begin.
pub fn button(set: &Setter, wide: f32, mark: char, name: &str, ink: Color32) -> Own {
    let said = meta(set, name, ink);
    let place = Rect::from_min_size(pos2(LEFT - 1.0, 0.0), vec2(said.size().x + 38.0, 26.0));
    let mut sheet = Sheet::default();
    sheet.mark(Align2::CENTER_CENTER, pos2(place.left() + 16.0, 13.0), set.icon(mark, 12.0, ink));
    sheet.mark(Align2::LEFT_CENTER, pos2(place.left() + 28.0, 13.0), said);
    sheet.size = vec2(wide, 34.0);
    Own { sheet, press: place, tools: Pos2::ZERO }
}

/// One that no conversation of Boite is of. It opens on what it was asked and what it gave.
pub struct Native<'a> {
    pub title: &'a str,
    pub runs: String,
    pub status: (&'static str, Color32),
    pub works: bool,
    pub time: Option<Span>,
    pub is_open: bool,
}

pub fn native(set: &Setter, wide: f32, of: Native) -> Own {
    let (theme, mut sheet) = (set.theme, Sheet::default());
    let (left, right) = (SIDE + 20.0, wide - SIDE);
    let tall = if of.runs.is_empty() { 38.0 } else { 58.0 };
    let middle = 19.0;
    let chevron = if of.is_open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
    sheet.mark(Align2::CENTER_CENTER, pos2(SIDE + 6.0, middle), set.icon(chevron, 12.0, theme.muted));
    let mut end = right;
    match of.time {
        Some(Span::Since(since)) => {
            sheet.clock(set, Align2::RIGHT_CENTER, pos2(end, middle), since, false);
            end -= crew::TIME;
        }
        Some(Span::Lasted(time)) => {
            let time = meta(set, time, theme.muted);
            sheet.mark(Align2::RIGHT_CENTER, pos2(end, middle), time.clone());
            end -= time.size().x + 6.0;
        }
        None => {}
    }
    let (status, ink) = of.status;
    let status = meta(set, status, ink);
    sheet.mark(Align2::RIGHT_CENTER, pos2(end, middle), status.clone());
    end -= status.size().x + 9.0;
    if of.works {
        crew::tone(theme, &mut sheet, pos2(end, middle), Tone::Works);
        end -= 6.0;
    }
    let title = set.line(of.title, Theme::text(Face::Medium, TEXT_META, theme.foreground), end - left - 8.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), title);
    if !of.runs.is_empty() {
        let runs = set.line(of.runs, Theme::text(Face::Text, TEXT_META, theme.muted), right - left);
        sheet.mark(Align2::LEFT_CENTER, pos2(left, middle + 21.0), runs);
    }
    let press = Rect::from_min_max(pos2(AROUND, 0.0), pos2(wide - AROUND, tall - BETWEEN));
    sheet.size = vec2(wide, tall);
    Own { sheet, press, tools: Pos2::ZERO }
}

/// What heads a part of the list, with how many it has. It folds under a press: its chevron shows once it did, and under
/// the pointer.
pub fn part(rows: &mut Rows, name: &str, count: usize, is_first: bool) -> bool {
    let (set, theme) = (rows.set, rows.set.theme);
    let is_open = !rows.is_flipped(name);
    let mut sheet = Sheet::default();
    let top = if is_first { 0.0 } else { 9.0 };
    let middle = top + 23.0;
    let place = Rect::from_min_max(pos2(AROUND, middle - 13.0), pos2(rows.wide - AROUND, middle + 13.0));
    sheet.press(place, name, Look::Bare, Order::Panel(crate::panel::Wish::Flip(name.into())));
    if !is_first {
        let line = Rect::from_min_size(pos2(AROUND, 6.0), vec2(rows.wide - 2.0 * AROUND, 1.0));
        sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
    }
    let title = set.line(name, Theme::text(Face::Title, TEXT_META, theme.muted), rows.wide - 100.0);
    let after = SIDE + title.size().x + 6.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(SIDE, middle), title);
    let count = set.line(count.to_string(), Theme::text(Face::Medium, TEXT_META, theme.subtle), f32::INFINITY);
    let at = pos2(after + count.size().x + 14.0, middle);
    sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), count);
    let chevron = if is_open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
    let chevron = set.icon(chevron, 14.0, theme.muted);
    if is_open {
        let mut aside = Sheet::default();
        aside.mark(Align2::CENTER_CENTER, at, chevron);
        sheet.aside(place, aside);
    } else {
        sheet.mark(Align2::CENTER_CENTER, at, chevron);
    }
    sheet.size.y = top + 38.0;
    rows.pressed(name, sheet);
    is_open
}
