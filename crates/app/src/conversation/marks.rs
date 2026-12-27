//! The words a person looks for, marked where they are read.

use super::{Place, Shown, Timeline};
use crate::{app::Order, find, sheet::Sheet, store::Conversation, theme::Theme};
use api::MessageId;
use egui::{Pos2, Rect, Ui, epaint::text::cursor::CCursor, pos2};

#[derive(Default)]
pub(super) struct Marks {
    needle: Vec<char>,
    /// The one the person is at: which of its message.
    at: Option<(MessageId, usize)>,
    /// It is to be brought in view.
    goes: bool,
    /// What was in view the last time, and where.
    seen: Vec<(usize, f32)>,
}

/// Where a person was: the message at the top and how far, or the end.
pub struct Reading(Option<(MessageId, f32)>);

/// Where the words are in what is laid out, a rectangle for each row they are on.
fn spots(sheet: &Sheet, needle: &[char]) -> Vec<Vec<Rect>> {
    let mut spots = Vec::new();
    for (at, galley) in sheet.texts() {
        for from in find::places(galley.text(), needle) {
            let start = galley.pos_from_cursor(CCursor { prefer_next_row: true, ..CCursor::new(from) });
            let end = galley.pos_from_cursor(CCursor { prefer_next_row: false, ..CCursor::new(from + needle.len()) });
            let by = at.to_vec2();
            let rects = if start.top() == end.top() {
                vec![Rect::from_min_max(start.min, end.max)]
            } else {
                let first = Rect::from_min_max(start.min, pos2(galley.rect.right(), start.bottom()));
                vec![first, Rect::from_min_max(pos2(galley.rect.left(), end.top()), end.max)]
            };
            spots.push(rects.into_iter().map(|rect| rect.translate(by)).collect());
        }
    }
    spots
}

impl Timeline {
    /// Marks these words, and brings one of them in view.
    pub fn find(&mut self, needle: &[char], at: Option<(MessageId, usize)>) {
        if self.marks.needle != needle || self.marks.at != at {
            self.marks.goes = at.is_some();
            (self.marks.needle, self.marks.at) = (needle.to_vec(), at);
            self.retry();
        }
    }

    pub fn reading(&self, open: &Conversation) -> Reading {
        let top = open.messages.get(self.first.0).filter(|_| self.place != Place::End);
        Reading(top.map(|message| (message.head.id, self.first.1)))
    }

    pub fn back_to(&mut self, open: &Conversation, Reading(at): Reading) {
        let place = at.and_then(|(id, top)| Some(Place::At(open.item(id)?, top)));
        self.place = place.unwrap_or(Place::End);
    }

    /// The older messages did not come. Whoever waited for one of them is told, and stays where they are.
    pub fn miss(&mut self) {
        (self.goal, self.missed) = (None, true);
    }

    /// Lets those that did not come be asked for once more.
    pub(super) fn retry(&mut self) {
        if std::mem::take(&mut self.missed) {
            self.asked = None;
        }
    }

    /// The conversation was read again, maybe with fewer of its messages.
    pub const fn reopened(&mut self) {
        (self.asked, self.missed) = (None, false);
    }

    /// Asks for the messages before those that are known, once.
    pub fn further(&mut self, open: &Conversation, orders: &mut Vec<Order>) {
        if let Some(before) = open.before.filter(|before| self.asked != Some(*before)) {
            self.asked = Some(before);
            orders.push(Order::Older(open.thread, before));
        }
    }

    /// Brings the place that is looked at in the middle of the view, unless it is in view.
    pub(super) fn turn_to(&mut self, shown: &Shown, tall: f32) {
        let Some((id, nth)) = self.marks.at.filter(|_| std::mem::take(&mut self.marks.goes)) else {
            return;
        };
        let Some(item) = shown.scene.open.item(id) else { return };
        self.height(shown, item);
        let Some(laid) = self.laid.get(&id) else { return };
        let spots = laid.sheet.as_ref().map_or(Vec::new(), |sheet| spots(sheet, &self.marks.needle));
        let spot = spots.get(nth.min(spots.len().saturating_sub(1))).and_then(|rects| rects.first());
        let strip = shown.turn(item).and_then(|turn| self.strips.get(&turn.id)).map_or(0.0, |strip| strip.tall);
        let at = laid.lead.size.y + strip + spot.map_or(0.0, |rect| rect.center().y);
        let top = self.marks.seen.iter().find(|(seen, _)| *seen == item).map(|(_, top)| top + at);
        if top.is_none_or(|top| !(40.0..tall - 40.0).contains(&top)) {
            self.place = Place::At(item, tall / 2.0 - at);
        }
    }

    pub(super) fn saw(&mut self, seen: &[(usize, f32)]) {
        self.marks.seen.clear();
        if !self.marks.needle.is_empty() {
            self.marks.seen.extend_from_slice(seen);
        }
    }

    /// Marks the words in a message that is drawn there.
    pub(super) fn mark(&self, ui: &Ui, theme: &Theme, id: MessageId, sheet: &Sheet, at: Pos2) {
        if self.marks.needle.is_empty() {
            return;
        }
        let spots = spots(sheet, &self.marks.needle);
        let on = self.marks.at.filter(|(of, _)| *of == id).map(|(_, nth)| nth.min(spots.len().saturating_sub(1)));
        for (nth, rects) in spots.iter().enumerate() {
            let ink = theme.accent.gamma_multiply(if on == Some(nth) { 0.5 } else { 0.22 });
            for rect in rects {
                ui.painter().rect_filled(rect.translate(at.to_vec2()).expand(1.0), 3, ink);
            }
        }
    }
}
