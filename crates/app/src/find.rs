//! The bar that finds words in the conversation on screen, and stays while a person goes from one place to the next.

mod list;

use crate::{
    app::{Order, View},
    composer,
    conversation::{Reading, Timeline},
    markdown::cut,
    said::choices,
    sheet::{Look, press},
    store::{Conversation, Message, Store},
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    MessageId, ThreadId,
    messages::{Part, Role, Text as Said},
    turns::unmarked,
};
use egui::{
    Align2, Area, FontId, Frame, Id, Key, Margin, Modifiers, Order as Layer, Rect, RichText, Sense, StrokeKind,
    TextEdit, Ui, UiBuilder, accesskit::Live, pos2, vec2,
};
use std::{borrow::Cow, collections::HashMap, mem};

const HINT: Text = Text("Find in conversation", "Chercher dans la conversation");
const NONE: Text = Text("No match", "Aucun résultat");
const COUNT: Text = Text("{at} of {all}", "{at} sur {all}");
const PREVIOUS: Text = Text("Previous match (Shift+Enter)", "Résultat précédent (Maj+Entrée)");
const NEXT: Text = Text("Next match (Enter)", "Résultat suivant (Entrée)");
const LIST: Text = Text("Show every match", "Voir tous les résultats");
const HIDE: Text = Text("Hide the matches", "Masquer les résultats");
const CANCEL: Text = Text("Close and go back to where you were (Escape)", "Fermer et revenir où vous lisiez (Échap)");

const TALL: f32 = 38.0;
const WRITES: f32 = 180.0;
const WIDE: f32 = 360.0;
const ROW: f32 = 46.0;
/// Enough to find one by its day or its words. Past that, more words do better.
const MOST: usize = 200;

/// A place where the words are: the message, its part, which one of that part from 0 and the letter there.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Hit {
    message: MessageId,
    part: usize,
    nth: usize,
    at: usize,
}

pub struct Bar {
    thread: ThreadId,
    written: String,
    /// What the hits are of.
    needle: Vec<char>,
    /// The places in each message, for one that did not change not to be read again.
    known: HashMap<MessageId, (u64, Vec<(usize, usize)>)>,
    hits: Vec<Hit>,
    /// The one it is at. The last one at first: what was just read is mostly what is looked for.
    at: Option<Hit>,
    listed: bool,
    /// Where the person was. They stay on a place that they chose in the list.
    back: Option<Reading>,
    /// What had the keyboard before.
    held: Option<Id>,
    /// It is to take the keyboard.
    calls: bool,
    /// It has the keyboard.
    holds: bool,
}

fn field() -> Id {
    Id::unique("find in conversation")
}

fn row_id(nth: usize) -> Id {
    Id::unique(("found", nth))
}

/// Letters without their case, one for one, for a place in them to be one in the text.
pub fn plain(text: &str) -> impl Iterator<Item = char> {
    text.chars().map(|letter| letter.to_lowercase().next().unwrap_or(letter))
}

/// Where the letters are in a text, each time after the end of the last one.
pub fn places(text: &str, needle: &[char]) -> Vec<usize> {
    let Some(first) = needle.first() else { return Vec::new() };
    let text: Vec<char> = plain(text).collect();
    let (mut at, mut found) = (0, Vec::new());
    while at + needle.len() <= text.len() {
        if text[at] == *first && text[at..].starts_with(needle) {
            found.push(at);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// Words as they are read: those that a mochi writes for the core are not among them, and neither are the choices that
/// the note under an answer says.
pub fn said<'a>(store: &Store, message: &Message, text: &'a Said) -> Cow<'a, str> {
    let is_of_mochi = store.thread(message.head.thread_id).is_some_and(|thread| thread.agent_session_id.is_some());
    let said = crate::web::points::shown(text);
    let is_answer = message.head.role == Role::Assistant;
    let said = if is_of_mochi && is_answer { unmarked(said) } else { said.into() };
    match said {
        said if !is_answer || message.streams() => said,
        Cow::Borrowed(said) => cut(said).0,
        Cow::Owned(said) => cut(&said).0.into_owned().into(),
    }
}

/// What a part of a message says, if it says something. The note under an answer is the part after its last one.
fn read<'a>(store: &Store, words: &Words, message: &'a Message, part: usize) -> Option<Cow<'a, str>> {
    match message.parts.get(part) {
        Some(Part::Text(text)) => Some(said(store, message, text)),
        Some(_) => None,
        None => choices::read(words, message).map(Cow::Owned),
    }
}

impl Bar {
    pub fn of(open: &Conversation, timeline: &mut Timeline, held: Option<Id>) -> Self {
        Self {
            thread: open.thread,
            written: String::new(),
            needle: Vec::new(),
            known: HashMap::new(),
            hits: Vec::new(),
            at: None,
            listed: false,
            back: Some(timeline.reading(open)),
            held,
            calls: true,
            holds: false,
        }
    }

    pub fn is_of(&self, thread: ThreadId) -> bool {
        self.thread == thread
    }

    /// Takes the keyboard again, with all that is written chosen.
    pub const fn call(&mut self) {
        self.calls = true;
    }

    /// Finds the words again where something changed.
    fn read(&mut self, store: &Store, words: &Words, open: &Conversation) {
        let needle: Vec<char> = plain(self.written.trim()).collect();
        let anew = needle != self.needle;
        if anew {
            self.needle = needle;
            self.known.clear();
        }
        let is_known = |message: &Message| {
            self.known.get(&message.head.id).is_some_and(|(revision, _)| *revision == message.revision)
        };
        if !anew && self.known.len() == open.messages.len() && open.messages.iter().all(is_known) {
            return;
        }
        let mut known = mem::take(&mut self.known);
        self.hits.clear();
        for message in &open.messages {
            let id = message.head.id;
            let of = match known.remove(&id).filter(|(revision, _)| *revision == message.revision) {
                Some(of) => of,
                None => {
                    let parts = 0..=message.parts.len();
                    let texts = parts.filter_map(|part| Some((part, read(store, words, message, part)?)));
                    let found = texts.flat_map(|(part, text)| {
                        places(&text, &self.needle).into_iter().map(move |at| (part, at)).collect::<Vec<_>>()
                    });
                    (message.revision, found.collect())
                }
            };
            // Those of a part follow one another: a letter that a long answer has thousands of times is counted once.
            let mut last = (usize::MAX, 0);
            for &(part, at) in &of.1 {
                last = (part, if last.0 == part { last.1 + 1 } else { 0 });
                self.hits.push(Hit { message: id, part, nth: last.1, at });
            }
            self.known.insert(id, of);
        }
        // More of them can have come before it.
        let stays = self.at.filter(|at| !anew && self.hits.contains(at));
        self.at = stays.or(self.hits.last().copied());
        self.listed &= !self.hits.is_empty();
    }

    fn index(&self) -> usize {
        self.hits.iter().position(|hit| Some(*hit) == self.at).unwrap_or_default()
    }

    fn step(&mut self, back: bool) {
        let count = self.hits.len();
        if count > 0 {
            self.at = Some(self.hits[(self.index() + if back { count - 1 } else { 1 }) % count]);
        }
    }

    /// Whether the keyboard is in it.
    pub const fn holds(&self) -> bool {
        self.holds
    }

    /// Draws it in the corner of the conversation, whose timeline marks the words. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View, page: Rect, timeline: &mut Timeline, orders: &mut Vec<Order>) -> bool {
        let Some(open) = view.store.open.as_ref().filter(|open| open.thread == self.thread) else {
            timeline.find(&[], None);
            return false;
        };
        if self.holds && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            if !self.listed {
                return self.close(ui, open, timeline);
            }
            (self.listed, self.calls) = (false, true);
        }
        self.read(view.store, view.set.words, open);
        // All that was said counts, and not only what the window holds of it.
        if !self.needle.is_empty() {
            timeline.further(open, orders);
        }
        let area = Area::new(Id::unique("find")).order(Layer::Foreground).constrain(false);
        let from = pos2(page.right() - 16.0, page.top() + 8.0);
        let area = area.pivot(Align2::RIGHT_TOP).fixed_pos(from);
        let most = (page.width() - 32.0).min(WIDE);
        let stays = area.show(ui.ctx(), |ui| self.draw(ui, view, open, most)).inner;
        let focused = ui.memory(egui::Memory::focused);
        self.holds = focused == Some(field()) || (0..self.hits.len().min(MOST)).any(|nth| focused == Some(row_id(nth)));
        if !stays {
            return self.close(ui, open, timeline);
        }
        timeline.find(&self.needle, self.at.map(|hit| (hit.message, hit.part, hit.nth)));
        true
    }

    /// The person is where they were again, and so is the keyboard.
    fn close(&mut self, ui: &Ui, open: &Conversation, timeline: &mut Timeline) -> bool {
        timeline.find(&[], None);
        if let Some(back) = self.back.take() {
            timeline.back_to(open, back);
        }
        ui.memory_mut(|memory| memory.request_focus(self.held.unwrap_or(composer::field())));
        false
    }

    fn draw(&mut self, ui: &mut Ui, view: &View, open: &Conversation, most: f32) -> bool {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let count = match (self.needle.is_empty(), self.hits.len()) {
            (true, _) => String::new(),
            (_, 0) => words.say(NONE).into(),
            (_, all) => {
                let at = (self.index() + 1).to_string();
                words.say(COUNT).replace("{at}", &at).replace("{all}", &all.to_string())
            }
        };
        let said = set.line(&count, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let counts = (said.size().x + 14.0).max(52.0);
        let bar = (10.0 + WRITES + counts + 3.0 * 30.0 + 4.0).min(most.max(280.0));
        let width = if self.listed { bar.max(most) } else { bar };
        let shown = self.hits.len().min(MOST);
        let days = if self.listed { self.days(view, open) } else { Vec::new() };
        let list = if self.listed {
            let heads = days.iter().filter(|day| day.is_some()).count() as f32 * 24.0;
            let more = if self.hits.len() > MOST { 26.0 } else { 0.0 };
            (shown as f32 * ROW + heads + more + 8.0).min(360.0).min(ui.ctx().content_rect().height() / 2.0)
        } else {
            0.0
        };
        let whole = ui.allocate_exact_size(vec2(width, TALL + list), Sense::hover()).0;
        ui.painter().add(theme.shadow().as_shape(whole, RADIUS_LG));
        ui.painter().rect(whole, RADIUS_LG, theme.overlay(), Theme::hairline(theme.edge), StrokeKind::Inside);
        let line = whole.with_max_y(whole.top() + TALL);

        self.write(ui, view, line, line.right() - counts - 94.0);
        let button = |right: f32, mark: char, name: &str| {
            let place = Rect::from_center_size(pos2(line.right() - right, line.center().y), vec2(28.0, 28.0));
            let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
            let mark = set.icon(mark, 14.0, theme.muted);
            ui.painter().galley(place.center() - mark.size() / 2.0, mark, theme.muted);
            pressed.on_hover_text(name).clicked()
        };
        let stays = !button(18.0, icon::CLOSE, words.say(CANCEL));
        if self.hits.is_empty() {
            let at = pos2(line.right() - 94.0 - said.size().x - 7.0, line.center().y - said.size().y / 2.0);
            let place = Rect::from_min_size(at, said.size());
            if !count.is_empty() {
                let told = ui.interact(place, ui.scope_id().with("none"), Sense::hover());
                told.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &count));
                ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Polite));
            }
            ui.painter().galley(at, said, theme.muted);
            return stays;
        }
        if button(48.0, icon::CHEVRON_DOWN, words.say(NEXT)) {
            self.step(false);
        }
        if button(78.0, icon::CHEVRON_UP, words.say(PREVIOUS)) {
            self.step(true);
        }
        let place = Rect::from_min_max(
            pos2(line.right() - 94.0 - counts, line.top() + 5.0),
            pos2(line.right() - 94.0, line.bottom() - 5.0),
        );
        let does = words.say(if self.listed { HIDE } else { LIST });
        let door = press(ui, ui.scope_id().with("count"), place, &count, Look::Bare, theme);
        ui.ctx().accesskit_node_builder(door.id, |node| {
            node.set_live(Live::Polite);
            node.set_expanded(self.listed);
            node.set_description(does);
        });
        ui.painter().galley(place.center() - said.size() / 2.0, said, theme.muted);
        if door.on_hover_text(does).clicked() {
            self.listed = !self.listed;
        } else if list > 0.0 {
            let place = whole.with_min_y(line.bottom());
            ui.painter().hline(place.x_range().shrink(1.0), place.top(), Theme::hairline(theme.border));
            ui.scope_builder(UiBuilder::new().max_rect(place.shrink(4.0)).id_salt("found"), |ui| {
                self.list(ui, view, open, &days);
            });
        }
        stays
    }

    fn write(&mut self, ui: &mut Ui, view: &View, line: Rect, right: f32) {
        let theme = view.set.theme;
        if self.calls && ui.is_sizing_pass() {
            // What is only measured cannot hold the keyboard.
            ui.ctx().request_repaint();
        } else if mem::take(&mut self.calls) {
            ui.memory_mut(|memory| memory.request_focus(field()));
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(self.written.chars().count()),
            );
            let mut state = TextEdit::load_state(ui.ctx(), field()).unwrap_or_default();
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), field());
        }
        if ui.memory(|memory| memory.has_focus(field())) {
            let (next, back, down) = ui.input_mut(|input| {
                let back = input.consume_key(Modifiers::SHIFT, Key::Enter);
                let next = input.consume_key(Modifiers::NONE, Key::Enter);
                (next, back, input.consume_key(Modifiers::NONE, Key::ArrowDown))
            });
            if next || back {
                self.step(back);
            }
            if down && !self.hits.is_empty() {
                self.listed = true;
                let nth = self.index().min(MOST - 1);
                ui.memory_mut(|memory| memory.request_focus(row_id(nth)));
            }
        }
        let inside = Rect::from_min_max(pos2(line.left() + 10.0, line.top() + 6.0), pos2(right, line.bottom() - 6.0));
        let hint = view.set.words.say(HINT);
        let edit = TextEdit::singleline(&mut self.written).id(field()).frame(Frame::NONE).margin(Margin::ZERO);
        let edit = edit.font(FontId::proportional(TEXT_BODY)).text_color(theme.foreground);
        let edit = edit.hint_text(RichText::new(hint).color(theme.suggestion)).desired_width(inside.width());
        let written = ui.place(inside, edit.align(Align2::LEFT_CENTER));
        ui.ctx().accesskit_node_builder(written.id, |node| node.set_label(hint));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(text: &str) -> Vec<char> {
        plain(text).collect()
    }

    #[test]
    fn words_are_found_whatever_their_case() {
        assert_eq!(places("Un Été, un été", &letters("été")), [3, 11]);
        assert_eq!(places("aaaa", &letters("aa")), [0, 2]);
        // One letter that becomes two when it is made small does not move what follows.
        assert_eq!(places("\u{130}stanbul report", &letters("REPORT")), [9]);
        assert!(places("anything", &[]).is_empty());
    }
}
