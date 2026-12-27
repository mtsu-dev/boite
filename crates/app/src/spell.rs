//! The words of the message that no dictionary of this system knows: a line under each, and others to put in its place.

mod cut;
mod reader;

use crate::{
    app::{Order, View},
    menu,
    sheet::Setter,
    texts::Text,
    theme::{TEXT_READING, icon},
};
use egui::{
    Context, Galley, Key, Modifiers, Pos2, Rect, Shape, Stroke, Ui, pos2, text::CCursor, text_edit::TextEditOutput,
};
use reader::{Ask, Reader, Said};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

const LEARN: Text = Text("Add to the dictionary", "Ajouter au dictionnaire");
const NO_IDEA: Text = Text("No suggestion", "Aucune suggestion");

/// A longer text was pasted, not written, in letters.
const MOST: usize = 20_000;
/// How many words are remembered.
const MANY: usize = 20_000;

#[derive(Default)]
pub struct Spell {
    reader: Option<Reader>,
    /// Whether a dictionary has them.
    known: HashMap<String, bool>,
    asked: HashSet<String>,
    /// The text that was cut last, and its words.
    text: String,
    words: Vec<(Range<usize>, String)>,
    /// The one whose menu is open, and what could be meant once that is known.
    chosen: Option<(Range<usize>, String, Option<Vec<String>>)>,
}

impl Spell {
    /// Draws what is wrong in the box that was just drawn, and changes the text when another word is chosen. Says where
    /// the caret goes then.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        drawn: &TextEditOutput,
        text: &mut String,
        orders: &mut Vec<Order>,
    ) -> Option<usize> {
        let kept = view.store.settings.get("window").and_then(|window| window.get("spelling"));
        if kept.and_then(|kept| kept.get("on")).and_then(Value::as_bool) == Some(false) {
            *self = Self::default();
            return None;
        }
        let learned = kept.and_then(|kept| kept.get("words")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let caret = drawn.cursor_range.map_or(0, |range| range.primary.index.0);
        let wrong = self.wrong(ui.ctx(), view.set.words.french, (text, caret), learned);
        let painter = ui.painter().with_clip_rect(drawn.text_clip_rect);
        let stroke = Stroke::new(1.0, view.set.theme.danger);
        for word in &wrong {
            for [from, to] in under(&drawn.galley, word) {
                let place = Rect::from_two_pos(from, to).translate(drawn.galley_pos.to_vec2());
                if painter.clip_rect().intersects(place.expand(2.0)) {
                    painter.add(wave(place, stroke));
                }
            }
        }
        self.choose(ui, view.set, (drawn, caret), wrong, text, orders)
    }

    /// The words that no dictionary has. The one being written is not judged before it ends.
    fn wrong(
        &mut self,
        ctx: &Context,
        french: bool,
        (text, caret): (&str, usize),
        learned: &[Value],
    ) -> Vec<Range<usize>> {
        if self.reader.as_ref().is_some_and(|reader| reader.french != french) {
            *self = Self::default();
        }
        while let Some(said) = self.reader.as_ref().and_then(Reader::hear) {
            match said {
                Said::Known(words) => self.known.extend(words),
                Said::Ideas(of, ideas) => {
                    if let Some((_, word, others)) = &mut self.chosen
                        && *word == of
                    {
                        *others = Some(ideas);
                    }
                }
            }
        }
        if self.text != text {
            self.text = text.into();
            self.words = if text.len() > MOST { Vec::new() } else { cut::words(text) };
        }
        if self.asked.len() > MANY {
            (self.asked, self.known) = Default::default();
        }
        let mut unknown = Vec::new();
        let mut wrong = Vec::new();
        for (place, word) in self.words.iter().filter(|(place, _)| place.end != caret) {
            match self.known.get(word) {
                Some(true) => {}
                Some(false) if learned.iter().any(|known| known.as_str() == Some(word)) => {}
                Some(false) => wrong.push(place.clone()),
                None if self.asked.contains(word) => {}
                None => {
                    self.asked.insert(word.clone());
                    unknown.push(word.clone());
                }
            }
        }
        if !unknown.is_empty() {
            // The dictionaries are read once something is written.
            self.reader.get_or_insert_with(|| Reader::start(ctx, french)).ask(Ask::Known(unknown));
        }
        wrong
    }

    /// The menu of a wrong word, from the second button or the keys that open one.
    fn choose(
        &mut self,
        ui: &Ui,
        set: &Setter,
        (drawn, caret): (&TextEditOutput, usize),
        wrong: Vec<Range<usize>>,
        text: &mut String,
        orders: &mut Vec<Order>,
    ) -> Option<usize> {
        let field = &drawn.response.response;
        let pointed = field.secondary_clicked().then(|| field.interact_pointer_pos()).flatten();
        let pointed = pointed.map(|at| drawn.galley.cursor_from_pos(at - drawn.galley_pos).index.0);
        let asks = ui.input(|input| input.modifiers == Modifiers::SHIFT && input.key_pressed(Key::F10));
        if let Some(at) = pointed.or_else(|| (asks && field.has_focus()).then_some(caret)) {
            let word = wrong.into_iter().find(|word| word.start <= at && at <= word.end);
            self.chosen = word.and_then(|word| {
                let (_, written) = self.words.iter().find(|(place, _)| *place == word)?;
                self.reader.as_ref()?.ask(Ask::Ideas(written.clone()));
                Some((word, written.clone(), None))
            });
        }
        let still =
            |(place, word, _): &(Range<usize>, String, _)| self.words.iter().any(|it| it.0 == *place && it.1 == *word);
        if !self.chosen.as_ref().is_some_and(still) {
            self.chosen = None;
        }
        let (place, word, ideas) = self.chosen.as_ref()?;
        let mut new = None;
        menu::beside(ui, field, |ui| {
            for idea in ideas.iter().flatten() {
                if menu::word(ui, set, idea) {
                    new = Some(idea.clone());
                }
            }
            if ideas.as_ref().is_some_and(Vec::is_empty) {
                menu::head(ui, set, set.words.say(NO_IDEA));
            }
            if ideas.is_some() {
                menu::rule(ui, set);
            }
            if menu::item(ui, set, icon::PLUS, set.words.say(LEARN)) {
                orders.push(Order::Accept(word.clone()));
            }
        });
        let new = new?;
        let byte = |letter: usize| text.char_indices().nth(letter).map_or(text.len(), |(byte, _)| byte);
        let bytes = byte(place.start)..byte(place.end);
        text.replace_range(bytes, &new);
        let end = place.start + new.chars().count();
        self.chosen = None;
        Some(end)
    }
}

/// Where a word is, once for each row it is on.
fn under(galley: &Galley, word: &Range<usize>) -> Vec<[Pos2; 2]> {
    let at = |letter| galley.pos_from_cursor(CCursor::new(letter));
    let foot = |place: Rect| pos2(place.left(), place.center().y + TEXT_READING * 0.5 + 1.0);
    let mut lines = Vec::new();
    let (mut from, mut last) = (at(word.start), at(word.start));
    for here in (word.start + 1..=word.end).map(at) {
        if here.top() != last.top() {
            lines.push([foot(from), foot(last)]);
            from = here;
        }
        last = here;
    }
    lines.push([foot(from), foot(last)]);
    lines
}

fn wave(place: Rect, stroke: Stroke) -> Shape {
    let count = (place.width() / 2.0).round().max(1.0) as usize;
    let point = |at: usize| {
        let down = if at.is_multiple_of(2) { 1.0 } else { -1.0 };
        pos2(place.left() + at as f32 * place.width() / count as f32, place.top() + down)
    };
    Shape::line((0..=count).map(point).collect(), stroke)
}
