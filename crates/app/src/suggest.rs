//! What the word being written can become: a command after `/`, a file of the project after `@`.

use crate::{
    app::{Order, View},
    cut,
    sheet::{Look, press},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme},
};
use egui::{Id, Key, Modifiers, Rect, StrokeKind, Ui, pos2, text::LayoutJob, vec2};
use std::ops::Range;

const WIDE: f32 = 420.0;
const LINE: f32 = 50.0;
const MOST: usize = 7;

#[derive(Default)]
pub struct Suggest {
    at: usize,
    /// The word it was put away on.
    away: Option<String>,
    asked: Option<String>,
    files: Vec<String>,
}

/// The word under the caret, and where it is in the text, in letters.
#[derive(Debug, PartialEq)]
enum Word {
    Command(String, Range<usize>),
    File(String, Range<usize>),
}

/// Something the word can become.
struct Choice {
    name: String,
    /// What a command is followed by.
    takes: String,
    about: String,
}

/// A command only begins a prompt; a file can be anywhere.
fn word(text: &str, caret: usize) -> Option<Word> {
    let letters: Vec<char> = text.chars().take(caret).collect();
    let start = letters.iter().rposition(|letter| letter.is_whitespace()).map_or(0, |space| space + 1);
    let written: String = letters.get(start + 1..)?.iter().collect();
    match letters.get(start)? {
        '/' if start == 0 && !written.contains('/') => Some(Word::Command(written, start..caret)),
        '@' => Some(Word::File(written, start..caret)),
        _ => None,
    }
}

impl Suggest {
    /// The files that answer what was asked last. An older answer is nothing.
    pub fn found(&mut self, query: &str, files: Vec<String>) {
        if self.asked.as_deref() == Some(query) {
            (self.files, self.at) = (files, 0);
        }
    }

    fn choices(&mut self, view: &View, word: &Word, orders: &mut Vec<Order>) -> Vec<Choice> {
        match word {
            Word::Command(written, _) => {
                let commands = view.store.open.as_ref().map_or(&[][..], |open| &open.commands);
                let written = written.to_lowercase();
                let mut found: Vec<_> =
                    commands.iter().filter(|command| command.name.to_lowercase().contains(&written)).collect();
                // Those that begin like it come first, in the order the agent gives.
                found.sort_by_key(|command| !command.name.to_lowercase().starts_with(&written));
                let choice = |command: &&api::threads::Command| Choice {
                    name: format!("/{}", command.name),
                    takes: command.hint.clone().unwrap_or_default(),
                    about: command.description.clone().unwrap_or_default(),
                };
                found.iter().take(MOST).map(choice).collect()
            }
            Word::File(written, _) => {
                if self.asked.as_ref() != Some(written) {
                    self.asked = Some(written.clone());
                    orders.extend(view.project().map(|project| Order::Find(project, written.clone())));
                }
                let choice = |path: &String| {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    Choice { name: name.into(), takes: String::new(), about: path.clone() }
                };
                self.files.iter().take(MOST).map(choice).collect()
            }
        }
    }

    /// Draws the choices above the box, and changes the text when one is taken. Says where the caret goes then.
    pub fn show(
        &mut self,
        ui: &Ui,
        view: &View,
        (text, caret): (&mut String, usize),
        below: Rect,
        orders: &mut Vec<Order>,
    ) -> Option<usize> {
        let Some(word) = word(text, caret) else {
            (self.away, self.at) = (None, 0);
            return None;
        };
        let choices = self.choices(view, &word, orders);
        let (Word::Command(written, range) | Word::File(written, range)) = &word;
        if choices.is_empty() || self.away.as_ref() == Some(written) {
            return None;
        }
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if key(Key::Escape) {
            self.away = Some(written.clone());
            return None;
        }
        let count = choices.len();
        self.at = match (key(Key::ArrowUp), key(Key::ArrowDown)) {
            (true, _) => (self.at + count - 1) % count,
            (_, true) => (self.at + 1) % count,
            _ => self.at.min(count - 1),
        };
        let taken = if key(Key::Enter) || key(Key::Tab) { Some(self.at) } else { None };
        let taken = self.card(ui, view, &choices, below).or(taken)?;
        let new = match word {
            Word::Command(..) => format!("{} ", choices[taken].name),
            Word::File(..) => format!("@{} ", choices[taken].about),
        };
        let byte = |letter: usize| text.char_indices().nth(letter).map_or(text.len(), |(byte, _)| byte);
        let bytes = byte(range.start)..byte(range.end);
        text.replace_range(bytes, &new);
        self.at = 0;
        Some(range.start + new.chars().count())
    }

    fn card(&mut self, ui: &Ui, view: &View, choices: &[Choice], below: Rect) -> Option<usize> {
        let (set, theme) = (view.set, view.set.theme);
        let size = vec2(WIDE.min(below.width()), choices.len() as f32 * LINE + 12.0);
        let place = Rect::from_min_size(pos2(below.left(), below.top() - 7.0 - size.y), size);
        ui.painter().add(theme.shadow().as_shape(place, RADIUS_LG));
        ui.painter().rect(place, RADIUS_LG, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        let mut taken = None;
        for (number, choice) in choices.iter().enumerate() {
            let top = place.top() + 6.0 + number as f32 * LINE;
            let line = Rect::from_min_size(pos2(place.left() + 6.0, top), vec2(place.width() - 12.0, LINE - 1.0));
            let pressed = press(ui, Id::unique(("suggested", number)), line, &choice.name, Look::Drawn, theme);
            if pressed.hovered() && ui.input(|input| input.pointer.is_moving()) {
                self.at = number;
            }
            let ground = if number == self.at { theme.surface_2.blend(theme.active) } else { theme.surface_2 };
            ui.painter().rect_filled(line, RADIUS_SM, ground);
            let mut name = LayoutJob::default();
            name.append(&choice.name, 0.0, Theme::text(Face::Mono, TEXT_META, theme.foreground));
            name.append(&choice.takes, 8.0, Theme::text(Face::Mono, TEXT_META, theme.subtle));
            let about = set.line(&choice.about, Theme::text(Face::Text, TEXT_META, theme.subtle), f32::INFINITY);
            for (said, middle) in [(set.job(name), 14.5), (about, 35.0)] {
                let half = said.size().y / 2.0;
                let row = Rect::from_x_y_ranges(
                    line.left() + 12.0..=line.right() - 8.0,
                    top + middle - half..=top + middle + half,
                );
                cut::line(ui, said, row, ground);
            }
            if pressed.clicked() {
                taken = Some(number);
            }
        }
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_begins_a_prompt_and_a_file_can_be_anywhere() {
        assert_eq!(word("/com", 4), Some(Word::Command("com".into(), 0..4)));
        assert_eq!(word("see /com", 8), None);
        assert_eq!(word("/home/me", 8), None, "a path is not a command");
        assert_eq!(word("lis @src/é", 10), Some(Word::File("src/é".into(), 4..10)));
        assert_eq!(word("me@home", 7), None);
        assert_eq!(word("@a b", 4), None, "the caret has left it");
    }
}
