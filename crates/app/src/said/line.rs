//! A line of small things in the middle of a conversation: what woke an agent, what changed, what folds.

use crate::{
    app::Order,
    runs::Fold,
    sheet::{Look, Setter, Sheet, Sign},
    store::Store,
    theme::{Face, TEXT_META, Theme, icon},
};
use egui::{Align2, Color32, Galley, Rect, Shape, Stroke, pos2, vec2};
use std::sync::Arc;

/// The height of a line.
pub(super) const TALL: f32 = 28.0;

/// A line of small things, one after the other.
pub(super) struct Line<'a> {
    set: &'a Setter<'a>,
    /// The marks of the agents.
    sheet: Sheet,
    /// From where each thing is.
    parts: Vec<(f32, Arc<Galley>)>,
    pub(super) right: f32,
    /// Its height: more than one line when its words wrap.
    pub(super) tall: f32,
    /// It has yet to happen: its rules are dashed, and the pointer is told so.
    pub(super) comes: bool,
    /// Where it leads.
    pub(super) goes: Option<Order>,
}

impl<'a> Line<'a> {
    pub(super) fn new(set: &'a Setter<'a>) -> Self {
        Self { set, sheet: Sheet::default(), parts: Vec::new(), right: 0.0, tall: TALL, comes: false, goes: None }
    }

    pub(super) fn add(&mut self, gap: f32, galley: Arc<Galley>) {
        let left = self.right + gap;
        self.right = left + galley.size().x;
        self.tall = self.tall.max(galley.size().y + 8.0);
        self.parts.push((left, galley));
    }

    pub(super) fn icon(&mut self, gap: f32, mark: char, ink: Color32) {
        self.add(gap, self.set.icon(mark, 13.0, ink));
    }

    pub(super) fn words(&mut self, gap: f32, words: &str, ink: Color32) {
        self.clip(gap, words, ink, f32::INFINITY);
    }

    /// The same, no longer than what the line has left of this.
    pub(super) fn clip(&mut self, gap: f32, words: &str, ink: Color32, room: f32) {
        let room = (room - self.right - gap).max(60.0);
        self.add(gap, self.set.line(words, Theme::text(Face::Text, TEXT_META, ink), room));
    }

    /// The mark of an agent.
    pub(super) fn agent(&mut self, gap: f32, store: &Store, provider: &str) {
        let at = pos2(self.right + gap + 7.0, TALL / 2.0);
        self.sheet.sign(at, Sign::Agent(provider.into(), store.agent(provider).into()));
        self.right += gap + 14.0;
    }

    /// Puts it where it stands. What unfolds under it is pressed, and says so under the pointer.
    pub(super) fn put(self, sheet: &mut Sheet, left: f32, name: &str, opens: Option<(bool, Fold)>) {
        let place = Rect::from_min_size(pos2(left - 6.0, 0.0), vec2(self.right + 30.0, self.tall));
        let middle = self.tall / 2.0;
        if let Some((open, fold)) = opens {
            sheet.press(place, name, Look::Drawn, Order::Fold(fold));
            let mark = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
            let mark = self.set.icon(mark, 12.0, self.set.theme.muted);
            let mut more = Sheet::default();
            more.mark(Align2::CENTER_CENTER, pos2(left + self.right + 12.0, middle), mark);
            sheet.aside(place, more);
        } else if let Some(order) = self.goes {
            sheet.press(place, name, Look::Drawn, order);
        } else {
            sheet.told(place, name, self.comes);
        }
        for (from, galley) in self.parts {
            sheet.mark(Align2::LEFT_CENTER, pos2(left + from, middle), galley);
        }
        sheet.place(&self.sheet, vec2(left, 0.0));
    }

    /// In the middle, between two rules.
    pub(super) fn ruled(self, width: f32, name: &str, opens: Option<(bool, Fold)>) -> Sheet {
        let (mut sheet, border) = (Sheet::default(), self.set.theme.border);
        let left = ((width - self.right) / 2.0).max(0.0);
        for (from, to) in [(0.0, left - 14.0), (left + self.right + 26.0, width)] {
            let rule = Rect::from_min_max(pos2(from, TALL / 2.0), pos2(to.max(from), TALL / 2.0 + 1.0));
            if self.comes {
                let dashes =
                    Shape::dashed_line(&[rule.left_top(), rule.right_top()], Stroke::new(1.0, border), 3.0, 3.0);
                dashes.into_iter().for_each(|dash| sheet.shape(dash));
            } else {
                sheet.fill(rule, 0, border, Color32::TRANSPARENT);
            }
        }
        self.put(&mut sheet, left, name, opens);
        sheet.size = vec2(width, TALL);
        sheet
    }
}
