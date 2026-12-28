//! The words a person looks for, marked where they are read.

use super::{Place, Shown, Timeline};
use crate::{
    app::Order,
    find::{self, said},
    runs::Fold,
    said::choices,
    sheet::{Lines, Sheet},
    store::{Conversation, Store},
    theme::Theme,
};
use api::{MessageId, messages::Part};
use egui::{Pos2, Rect, Ui};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(super) struct Marks {
    needle: Vec<char>,
    /// The one the person is at: the message, its part, and which of that part.
    at: Option<At>,
    /// Which of those that its message shows it is.
    nth: usize,
    /// What it was counted in: the message as it was, and how it showed.
    counted: Option<(u64, u64)>,
    /// It is to be brought in view.
    goes: bool,
    /// What was in view the last time, and where.
    seen: Vec<(usize, f32)>,
    /// What was opened for one of them to show, and folds again with the search.
    opened: Vec<Fold>,
}

/// A place of the words: the message, its part, and which of that part.
pub type At = (MessageId, usize, usize);

impl Marks {
    /// The person opened that themselves, or folded it.
    pub fn leaves(&mut self, fold: Fold) {
        self.opened.retain(|opened| *opened != fold);
    }
}

/// Where a person was: the message at the top and how far, or the end.
pub struct Reading(Option<(MessageId, f32)>);

/// Where the words are in a message, read once for as long as neither changes: it can be a megabyte.
#[derive(Default)]
pub(super) struct Spots(RefCell<Option<Read>>);

/// The words, and for each time they are there a rectangle for each row they are on.
type Read = (Vec<char>, Rc<Vec<Vec<Rect>>>);

impl Spots {
    fn of(&self, sheet: &Sheet, needle: &[char]) -> Rc<Vec<Vec<Rect>>> {
        let mut read = self.0.borrow_mut();
        if let Some((of, spots)) = &*read
            && of == needle
        {
            return spots.clone();
        }
        read.insert((needle.to_vec(), Rc::new(spots(sheet, needle)))).1.clone()
    }
}

/// Where the words are in what is laid out, a rectangle for each row they are on.
fn spots(sheet: &Sheet, needle: &[char]) -> Vec<Vec<Rect>> {
    let mut spots = Vec::new();
    for (at, galley) in sheet.texts() {
        let lines = Lines::of(galley);
        for from in find::places(galley.text(), needle) {
            let boxes = lines.boxes(&(from..from + needle.len())).into_iter();
            spots.push(boxes.map(|rect| rect.translate(at.to_vec2())).collect());
        }
    }
    spots
}

impl Timeline {
    /// Marks these words, and brings one of them in view.
    pub fn find(&mut self, needle: &[char], at: Option<At>) {
        if self.marks.needle != needle || self.marks.at != at {
            self.marks.goes = at.is_some();
            (self.marks.needle, self.marks.at, self.marks.counted) = (needle.to_vec(), at, None);
            self.retry();
        }
    }

    /// Opens what the place that is looked at waits behind. Says whether it had to.
    pub(super) fn uncover(&mut self, open: &Conversation) -> bool {
        let at = self.marks.at.filter(|_| self.marks.goes);
        let Some((item, part)) = at.and_then(|(id, part, _)| Some((open.item(id)?, part))) else { return false };
        let (message, shapes) = (&open.messages[item], &self.shapes.1);
        // The note under an answer, which waits with the steps when a choice of theirs is in it.
        let is_note = part == message.parts.len();
        let waits = if is_note { choices::left_out(message, shapes.left(message.head.id)) } else { Some(part) };
        let mut folds = shapes.over(open, item, waits);
        folds.extend(is_note.then_some(Fold::Choices(message.head.id)));
        folds.retain(|fold| !self.folds.contains(fold));
        if folds.is_empty() {
            return false;
        }
        self.folds.extend(&folds);
        self.marks.opened.append(&mut folds);
        self.renew();
        true
    }

    /// Reads which of the places that its message shows is the one that is looked at.
    pub(super) fn count(&mut self, store: &Store, open: &Conversation) {
        let Some((id, part, nth)) = self.marks.at else { return };
        let Some(item) = open.item(id) else { return };
        let (message, shapes) = (&open.messages[item], &self.shapes.1);
        let counted = Some((message.revision, shapes.key(open, item)));
        if self.marks.counted == counted {
            return;
        }
        let before = message.parts.iter().enumerate().take(part).filter(|(part, _)| shapes.draws(open, item, *part));
        let before = before.map(|(_, part)| match part {
            Part::Text(text) => find::places(&said(store, message, text), &self.marks.needle).len(),
            _ => 0,
        });
        (self.marks.nth, self.marks.counted) = (before.sum::<usize>() + nth, counted);
    }

    pub fn reading(&mut self, open: &Conversation) -> Reading {
        self.marks.opened.clear();
        let top = open.messages.get(self.first.0).filter(|_| self.place != Place::End);
        Reading(top.map(|message| (message.head.id, self.first.1)))
    }

    pub fn back_to(&mut self, open: &Conversation, Reading(at): Reading) {
        let opened = std::mem::take(&mut self.marks.opened);
        if !opened.is_empty() {
            self.folds.retain(|fold| !opened.contains(fold));
            self.renew();
        }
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
        let Some((id, ..)) = self.marks.at.filter(|_| std::mem::take(&mut self.marks.goes)) else {
            return;
        };
        let Some(item) = shown.scene.open.item(id) else { return };
        self.height(shown, item);
        let Some(laid) = self.laid.get(&id) else { return };
        let spots = laid.sheet.as_ref().map(|sheet| laid.spots.of(sheet, &self.marks.needle)).unwrap_or_default();
        let spot = spots.get(self.marks.nth.min(spots.len().saturating_sub(1))).and_then(|rects| rects.first());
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
    pub(super) fn mark(&self, ui: &Ui, theme: &Theme, id: MessageId, (sheet, spots): (&Sheet, &Spots), at: Pos2) {
        if self.marks.needle.is_empty() {
            return;
        }
        let spots = spots.of(sheet, &self.marks.needle);
        let on = self.marks.at.filter(|(of, ..)| *of == id).map(|_| self.marks.nth.min(spots.len().saturating_sub(1)));
        for (nth, rects) in spots.iter().enumerate() {
            let ink = theme.accent.gamma_multiply(if on == Some(nth) { 0.5 } else { 0.22 });
            for rect in rects.iter().map(|rect| rect.translate(at.to_vec2()).expand(1.0)) {
                if ui.is_rect_visible(rect) {
                    ui.painter().rect_filled(rect, 3, ink);
                }
            }
        }
    }
}
