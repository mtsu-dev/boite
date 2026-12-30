//! What the word being written can become: a command after `/`, a file of the project after `@`.

use crate::{
    app::{Order, View},
    commands::{self, Does},
    cut,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme},
};
use api::{ProjectId, projects::Files};
use egui::{
    Id, Key, Modifiers, Rect, Role, ScrollArea, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo,
    containers::scroll_area::ScrollBarVisibility, pos2, text::LayoutJob, vec2,
};
use std::ops::Range;

const NO_SUCH_FILE: Text = Text("No file matches", "Aucun fichier ne correspond");
const NO_FILES: Text = Text("This folder has no files yet", "Ce dossier n'a encore aucun fichier");
const MORE: Text = Text("{} more, keep typing", "{} de plus, continuez à taper");
const WIDE: f32 = 420.0;
const LINE: f32 = 50.0;
/// The name of a group, and the most that shows without scrolling.
const HEAD: f32 = 34.0;
const TALL: f32 = 418.0;
/// How many files there are that do not show.
const FOOT: f32 = 30.0;
/// How many files are offered.
const FILES: usize = 7;

#[derive(Default)]
pub struct Suggest {
    /// The list shows, and has the arrows, Enter, Tab and Escape.
    pub open: bool,
    at: usize,
    /// The word it was put away on.
    away: Option<String>,
    /// The word whose files these are, and their project.
    asked: Option<(ProjectId, String)>,
    files: Vec<String>,
    /// How many more of them there are.
    more: usize,
    /// The folder has no such file.
    none: bool,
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
    /// The keys that do the same.
    keys: String,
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
    /// What was asked of the core before may be lost with it.
    pub fn again(&mut self) {
        self.asked = None;
    }

    /// The files that answer what was asked last. An older answer is nothing.
    pub fn found(&mut self, project: ProjectId, query: &str, Files { files, total, .. }: Files) {
        if self.asked.as_ref().is_some_and(|(of, word)| *of == project && word == query) {
            self.more = total.saturating_sub(files.len().min(FILES));
            (self.none, self.files, self.at) = (files.is_empty(), files, 0);
        }
    }

    fn choices(&mut self, view: &View, word: &Word, queued: bool, orders: &mut Vec<Order>) -> Vec<Choice> {
        match word {
            Word::Command(written, _) => named(view, &written.to_lowercase(), queued),
            Word::File(written, _) => {
                // Nobody answers while the core is away: it is asked once it is back.
                let there = view.project().filter(|_| view.store.connected);
                let asks = there.map(|project| (project, written.clone()));
                if self.asked != asks {
                    if self.asked.as_ref().map(|(of, _)| of) != asks.as_ref().map(|(of, _)| of) {
                        // Those of another project are no answer, even for a moment.
                        (self.files, self.more) = (Vec::new(), 0);
                    }
                    orders.extend(asks.clone().map(|(project, word)| Order::Find(project, word)));
                    (self.asked, self.none) = (asks, false);
                }
                let choice = |path: &String| {
                    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                    let does = Does::Writes(format!("@{path} "));
                    Choice {
                        name: name.into(),
                        takes: String::new(),
                        keys: String::new(),
                        about: folder.into(),
                        does,
                        part: None,
                    }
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
        self.open = false;
        let Some(word) = word(text, caret) else {
            // There may be other files by the next time.
            (self.away, self.at, self.asked, self.files) = (None, 0, None, Vec::new());
            return None;
        };
        let choices = self.choices(view, &word, queued, orders);
        let (Word::Command(written, range) | Word::File(written, range)) = &word;
        if choices.is_empty() || self.away.as_ref() == Some(written) {
            if self.none && matches!(word, Word::File(..)) {
                nothing(ui, view, if written.is_empty() { NO_FILES } else { NO_SUCH_FILE }, below);
            }
            return None;
        }
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if key(Key::Escape) {
            self.away = Some(written.clone());
            return None;
        }
        self.open = true;
        let (count, before) = (choices.len(), self.at);
        self.at = match (key(Key::ArrowUp), key(Key::ArrowDown)) {
            (true, _) => (self.at + count - 1) % count,
            (_, true) => (self.at + 1) % count,
            _ => self.at.min(count - 1),
        };
        let more = if matches!(word, Word::File(..)) { self.more } else { 0 };
        let taken = if key(Key::Enter) || key(Key::Tab) { Some(self.at) } else { None };
        let taken = self.card(ui, view, &choices, (below, more), self.at != before).or(taken)?;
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
        (self.at, self.open) = (0, false);
        Some(range.start + new.chars().count())
    }

    /// The card over the box. `moved` when the keys went to another line, which has to be in view.
    fn card(
        &mut self,
        ui: &mut Ui,
        view: &View,
        choices: &[Choice],
        (below, more): (Rect, usize),
        moved: bool,
    ) -> Option<usize> {
        let theme = view.set.theme;
        let heads =
            |number: usize| choices[number].part.filter(|part| number == 0 || choices[number - 1].part != Some(part));
        let whole: f32 = (0..choices.len()).map(|number| LINE + heads(number).map_or(0.0, |_| HEAD)).sum();
        let foot = if more > 0 { FOOT } else { 0.0 };
        let size = vec2(WIDE.min(below.width()), (whole + foot + 12.0).min(TALL).min(below.top() - 60.0));
        let place = Rect::from_min_size(pos2(below.left(), below.top() - 7.0 - size.y), size);
        ui.painter().add(theme.shadow().as_shape(place, RADIUS_LG));
        ui.painter().rect(
            place,
            RADIUS_LG,
            theme.overlay(),
            Theme::hairline(theme.overlay().blend(theme.edge)),
            StrokeKind::Inside,
        );
        // The conversation is under it.
        ui.interact(place, Id::unique("suggestions"), Sense::click_and_drag());
        if more > 0 {
            let said = view.set.words.fill(MORE, more);
            let line = place.shrink(6.0).with_min_y(place.bottom() - 6.0 - foot);
            let galley = crate::sheet::meta(view.set, &said, theme.subtle);
            ui.painter().galley(line.left_center() + vec2(12.0, -galley.size().y / 2.0), galley, theme.subtle);
            let told = ui.interact(line, Id::unique("more files"), Sense::hover());
            told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        }
        let place = place.with_max_y(place.bottom() - foot);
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
                cut::foot(ui, place.shrink(1.0), theme.overlay());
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
        let ground = if number == self.at { theme.overlay().blend(theme.active) } else { theme.overlay() };
        ui.painter().rect_filled(line, RADIUS_SM, ground);
        let mut name = LayoutJob::default();
        name.append(&choice.name, 0.0, Theme::text(Face::Mono, TEXT_META, theme.foreground));
        name.append(&choice.takes, 8.0, Theme::text(Face::Mono, TEXT_META, theme.subtle));
        let first = if choice.about.is_empty() { line.height() / 2.0 } else { 14.5 };
        let about = set.line(&choice.about, Theme::text(Face::Text, TEXT_META, theme.subtle), f32::INFINITY);
        let keys = set.line(&choice.keys, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let end = line.right() - 12.0 - keys.size().x;
        let left = if choice.keys.is_empty() { line.right() } else { end };
        ui.painter().galley(pos2(end, line.top() + first - keys.size().y / 2.0), keys, theme.muted);
        for (said, middle, right) in [(set.job(name), first, left), (about, 35.0, line.right())] {
            let half = said.size().y / 2.0;
            let row = Rect::from_x_y_ranges(
                line.left() + 12.0..=right - 8.0,
                line.top() + middle - half..=line.top() + middle + half,
            );
            cut::line(ui, said, row);
        }
        pressed.clicked()
    }
}

/// Says over the box that there is no file to name.
fn nothing(ui: &Ui, view: &View, text: Text, below: Rect) {
    let (set, theme) = (view.set, view.set.theme);
    let said = crate::sheet::meta(set, set.words.say(text), theme.muted);
    let size = said.size() + vec2(28.0, 18.0);
    let place = Rect::from_min_size(pos2(below.left(), below.top() - 7.0 - size.y), size);
    ui.painter().rect(
        place,
        RADIUS_LG,
        theme.overlay(),
        Theme::hairline(theme.overlay().blend(theme.edge)),
        StrokeKind::Inside,
    );
    ui.painter().galley(place.min + vec2(14.0, 9.0), said, theme.muted);
    let told = ui.interact(place, Id::unique("no file"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, set.words.say(text)));
}

/// The commands that have this in their name: those of the agent, in its order, then those of Boite. Those that begin
/// like it come first in each.
fn named(view: &View, written: &str, queued: bool) -> Vec<Choice> {
    let words = view.set.words;
    let commands = view.store.open.as_ref().map_or(&[][..], |open| &open.commands);
    let theirs = commands.iter().map(|command| Choice {
        name: format!("/{}", command.name),
        takes: command.hint.clone().unwrap_or_default(),
        keys: String::new(),
        about: command.description.clone().unwrap_or_default(),
        does: Does::Writes(format!("/{} ", command.name)),
        part: Some(words.whose(false)),
    });
    let own = commands::own(view, queued).into_iter().map(|own| Choice {
        name: own.name.into(),
        takes: own.takes.map(|takes| words.say(takes).into()).unwrap_or_default(),
        keys: view.store.chords.label(&format!("composer-{}", &own.name[1..]), words.french).unwrap_or_default(),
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
