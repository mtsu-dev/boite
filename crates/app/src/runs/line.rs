//! A line of what an agent did: its sign, its words, how long it took.

use super::{Fold, GAP, LINE, MIDDLE, SOON};
use crate::{
    app::Order,
    decision::Verdict,
    sheet::{Look, Setter, Sheet, meta},
    theme::{Face, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::Time;
use egui::{Align2, Color32, Galley, Pos2, Rect, TextFormat, pos2, text::LayoutJob, vec2};
use std::sync::Arc;

/// Where the words of a line start, after its icon.
const WORDS: f32 = 33.0;

/// What follows the words of a line, from their end, and what of it shows only under the pointer.
pub struct Line<'a> {
    set: &'a Setter<'a>,
    sheet: Sheet,
    more: Sheet,
    right: f32,
    /// What an icon says, in words.
    pub(super) tells: String,
}

impl<'a> Line<'a> {
    pub fn new(set: &'a Setter<'a>) -> Self {
        Self { set, sheet: Sheet::default(), more: Sheet::default(), right: 0.0, tells: String::new() }
    }

    pub fn add(&mut self, gap: f32, galley: Arc<Galley>) {
        if !galley.is_empty() {
            let left = self.right + gap;
            self.right = left + galley.size().x;
            self.sheet.mark(Align2::LEFT_CENTER, pos2(left, MIDDLE), galley);
        }
    }

    /// What it left, on a ground of its own.
    pub(super) fn badge(&mut self, gap: f32, said: &str) {
        let (left, theme) = (self.right + gap, self.set.theme);
        let said = meta(self.set, said, theme.muted);
        let ground =
            Rect::from_center_size(pos2(left + said.size().x / 2.0 + 7.0, MIDDLE), vec2(said.size().x + 14.0, 18.0));
        self.sheet.fill(ground, RADIUS_SM, theme.surface_2, theme.border);
        self.right = left;
        self.add(7.0, said);
        self.right = ground.right();
    }

    pub(super) fn dot(&mut self, ink: Color32) {
        let place = Rect::from_center_size(pos2(self.right + 11.0, MIDDLE), vec2(6.0, 6.0));
        self.sheet.fill(place, 3, ink, Color32::TRANSPARENT);
        self.right += 14.0;
    }

    pub(super) fn verdict(&mut self, verdict: Option<Verdict>) {
        let (theme, words) = (self.set.theme, self.set.words);
        let Some((mark, name, ink)) = verdict.map(|verdict| verdict.look(theme)) else { return };
        self.add(8.0, self.set.icon(mark, 13.0, ink));
        self.add(4.0, meta(self.set, words.say(name), ink));
    }

    /// How long it took, or a clock and an arc while it goes on.
    pub(super) fn time(&mut self, from: Option<Time>, to: Option<Time>, live: bool, open: bool) {
        let (set, left) = (self.set, self.right + 8.0);
        let Some(from) = from else {
            // Nothing says since when, but it goes on all the same.
            if live {
                self.sheet.spin(pos2(left + 6.0, MIDDLE));
                self.right = left + 12.0;
            }
            return;
        };
        if live {
            self.sheet.clock(set, Align2::LEFT_CENTER, pos2(left, MIDDLE), from, true);
            // As wide as an hour in digits, for what follows to stay in place.
            self.right = left + 90.0;
        } else if let Some(to) = to.filter(|to| to.0 - from.0 >= SOON) {
            let time = meta(set, set.words.lasted((to.0 - from.0) as f32 / 1000.0), set.theme.muted);
            self.right = left + time.size().x;
            let sheet = if open { &mut self.sheet } else { &mut self.more };
            sheet.mark(Align2::LEFT_CENTER, pos2(left, MIDDLE), time);
        }
    }

    /// The whole line: its words take what room the rest leaves. It is pressed when there is something to open.
    pub fn end(self, mark: char, says: &str, face: TextFormat, width: f32, opens: Option<(bool, Fold)>) -> Sheet {
        let words = self.set.line(says, face, width - WORDS - self.right - after(opens));
        self.put(mark, (says, words), opens)
    }

    /// The same for words that take two lines at most. When they are `all` there is and nothing of them is cut, there is
    /// nothing more to open.
    pub(super) fn end_on_two(
        self,
        mark: char,
        (says, all): (&str, bool),
        width: f32,
        opens: Option<(bool, Fold)>,
    ) -> Sheet {
        let face = Theme::text(Face::Text, TEXT_META, self.set.theme.muted);
        let mut job = LayoutJob::single_section(says.into(), face);
        (job.wrap.max_width, job.wrap.max_rows) = (width - WORDS - self.right - after(opens), 2);
        let words = self.set.job(job);
        let opens = opens.filter(|(open, _)| *open || !all || words.elided);
        self.put(mark, (says, words), opens)
    }

    /// Its sign and its words, then the rest beside the first line of them.
    fn put(mut self, mark: char, (says, words): (&str, Arc<Galley>), opens: Option<(bool, Fold)>) -> Sheet {
        let (mut line, set) = (Sheet::default(), self.set);
        let by = vec2(WORDS + words.size().x, 0.0);
        let over = (LINE - words.rows.first().map_or(LINE, |row| row.height())) / 2.0;
        let tall = if words.rows.len() > 1 { words.size().y + over * 2.0 } else { LINE };
        if let Some((open, _)) = opens {
            let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
            let at = pos2(self.right + 14.0, MIDDLE);
            self.more.mark(Align2::CENTER_CENTER, at, set.icon(chevron, 12.0, set.theme.muted));
        }
        let place = Rect::from_min_size(Pos2::ZERO, vec2(by.x + self.right + after(opens), tall));
        if let Some((_, fold)) = opens {
            line.press(place, format!("{says}{}", self.tells), Look::Bare, Order::Fold(fold));
        }
        line.mark(Align2::CENTER_CENTER, pos2(15.5, MIDDLE), set.icon(mark, 15.0, set.theme.muted));
        line.mark(Align2::LEFT_CENTER, pos2(WORDS, tall / 2.0), words);
        line.place(&self.sheet, by);
        let mut more = Sheet::default();
        more.place(&self.more, by);
        line.aside(place, more);
        line.size.y = tall;
        line
    }
}

/// The room of the arrow of what opens.
const fn after(opens: Option<(bool, Fold)>) -> f32 {
    if opens.is_some() { 28.0 } else { 0.0 }
}

pub fn under(sheet: &mut Sheet, more: &Sheet, left: f32) {
    let top = sheet.size.y + GAP;
    sheet.place(more, vec2(left, top));
}
