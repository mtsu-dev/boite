//! What the word being written can become: a command after `/`, a file of the project after `@`.

use crate::{
    app::{Order, View},
    commands::{self, Does},
    cut,
    sheet::{Look, press},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme},
};
use egui::{
    Id, Key, Modifiers, Rect, ScrollArea, Sense, StrokeKind, Ui, UiBuilder,
    containers::scroll_area::ScrollBarVisibility, pos2, text::LayoutJob, vec2,
};
use std::ops::Range;

const WIDE: f32 = 420.0;
const LINE: f32 = 50.0;
/// The name of a group, and the most that shows without scrolling.
const HEAD: f32 = 34.0;
const TALL: f32 = 418.0;
/// How many files are offered.
const FILES: usize = 7;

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
    does: Does,
    /// Whose command it is.
    part: Option<&'static str>,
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

    fn choices(&mut self, view: &View, word: &Word, queued: bool, orders: &mut Vec<Order>) -> Vec<Choice> {
        match word {
            Word::Command(written, _) => named(view, &written.to_lowercase(), queued),
            Word::File(written, _) => {
                if self.asked.as_ref() != Some(written) {
                    self.asked = Some(written.clone());
                    orders.extend(view.project().map(|project| Order::Find(project, written.clone())));
                }
                let choice = |path: &String| {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    let does = Does::Writes(format!("@{path} "));
                    Choice { name: name.into(), takes: String::new(), about: path.clone(), does, part: None }
                };
                self.files.iter().take(FILES).map(choice).collect()
            }
        }
    }

    /// Draws the choices above the box, and changes the text when one is taken. Says where the caret goes then.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (text, caret, queued): (&mut String, usize, bool),
        below: Rect,
        orders: &mut Vec<Order>,
    ) -> Option<usize> {
        let Some(word) = word(text, caret) else {
            (self.away, self.at) = (None, 0);
            return None;
        };
        let choices = self.choices(view, &word, queued, orders);
        let (Word::Command(written, range) | Word::File(written, range)) = &word;
        if choices.is_empty() || self.away.as_ref() == Some(written) {
            return None;
        }
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if key(Key::Escape) {
            self.away = Some(written.clone());
            return None;
        }
        let (count, before) = (choices.len(), self.at);
        self.at = match (key(Key::ArrowUp), key(Key::ArrowDown)) {
            (true, _) => (self.at + count - 1) % count,
            (_, true) => (self.at + 1) % count,
            _ => self.at.min(count - 1),
        };
        let taken = if key(Key::Enter) || key(Key::Tab) { Some(self.at) } else { None };
        let taken = self.card(ui, view, &choices, below, self.at != before).or(taken)?;
        let new = match &choices[taken].does {
            Does::Writes(text) => text.clone(),
            Does::Orders(order) => {
                orders.push(order.clone());
                String::new()
            }
            Does::Opens(what) => {
                commands::open(view, what);
                String::new()
            }
        };
        let byte = |letter: usize| text.char_indices().nth(letter).map_or(text.len(), |(byte, _)| byte);
        let bytes = byte(range.start)..byte(range.end);
        text.replace_range(bytes, &new);
        self.at = 0;
        Some(range.start + new.chars().count())
    }

    /// The card over the box. `moved` when the keys went to another line, which has to be in view.
    fn card(&mut self, ui: &mut Ui, view: &View, choices: &[Choice], below: Rect, moved: bool) -> Option<usize> {
        let theme = view.set.theme;
        let heads =
            |number: usize| choices[number].part.filter(|part| number == 0 || choices[number - 1].part != Some(part));
        let whole: f32 = (0..choices.len()).map(|number| LINE + heads(number).map_or(0.0, |_| HEAD)).sum();
        let size = vec2(WIDE.min(below.width()), (whole + 12.0).min(TALL).min(below.top() - 60.0));
        let place = Rect::from_min_size(pos2(below.left(), below.top() - 7.0 - size.y), size);
        ui.painter().add(theme.shadow().as_shape(place, RADIUS_LG));
        ui.painter().rect(place, RADIUS_LG, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        // The conversation is under it.
        ui.interact(place, Id::unique("suggestions"), Sense::click_and_drag());
        let mut taken = None;
        ui.scope_builder(UiBuilder::new().max_rect(place.shrink(6.0)).id_salt("suggestions"), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let scroll = ScrollArea::vertical().auto_shrink(false).max_height(place.height() - 12.0);
            let seen = scroll.scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                for (number, choice) in choices.iter().enumerate() {
                    if let Some(part) = heads(number) {
                        let line = ui.allocate_response(vec2(ui.available_width(), HEAD), Sense::hover()).rect;
                        let part =
                            view.set.line(part, Theme::text(Face::Title, TEXT_META, theme.foreground), f32::INFINITY);
                        ui.painter().galley(
                            line.left_center() + vec2(12.0, 1.0 - part.size().y / 2.0),
                            part,
                            theme.foreground,
                        );
                    }
                    let line = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
                    if moved && number == self.at {
                        ui.scroll_to_rect(line, None);
                    }
                    if ui.is_rect_visible(line) && self.line(ui, view, (number, choice), line) {
                        taken = Some(number);
                    }
                }
            });
            if seen.content_size.y - seen.state.clamped_offset().y > place.height() {
                cut::foot(ui, place.shrink(1.0), theme.surface_2);
            }
        });
        taken
    }

    fn line(&mut self, ui: &Ui, view: &View, (number, choice): (usize, &Choice), place: Rect) -> bool {
        let (set, theme) = (view.set, view.set.theme);
        let line = place.with_max_y(place.bottom() - 1.0);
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
                line.top() + middle - half..=line.top() + middle + half,
            );
            cut::line(ui, said, row, ground);
        }
        pressed.clicked()
    }
}

/// The commands that have this in their name: those of the agent, in its order, then those of Boite. Those that begin
/// like it come first in each.
fn named(view: &View, written: &str, queued: bool) -> Vec<Choice> {
    let words = view.set.words;
    let commands = view.store.open.as_ref().map_or(&[][..], |open| &open.commands);
    let theirs = commands.iter().map(|command| Choice {
        name: format!("/{}", command.name),
        takes: command.hint.clone().unwrap_or_default(),
        about: command.description.clone().unwrap_or_default(),
        does: Does::Writes(format!("/{} ", command.name)),
        part: Some(words.whose(false)),
    });
    let own = commands::own(view, queued).into_iter().map(|own| Choice {
        name: own.name.into(),
        takes: own.takes.map(|takes| words.say(takes).into()).unwrap_or_default(),
        about: words.say(own.about).into(),
        does: own.does,
        part: Some(words.whose(true)),
    });
    let mut found: Vec<Choice> = theirs.collect();
    // An agent may have one of the same name: it is the one that is meant.
    let own = own.filter(|own| !commands.iter().any(|command| own.name[1..] == command.name));
    found.extend(own.collect::<Vec<_>>());
    found.retain(|choice| choice.name.to_lowercase().trim_start_matches('/').contains(written));
    found.sort_by_key(|choice| {
        let begins = choice.name.to_lowercase().trim_start_matches('/').starts_with(written);
        (choice.part == Some(words.whose(true)), !begins)
    });
    found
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
