//! The box a person writes in: the text, the files that go with it, and the row under them.

mod above;
mod act;
mod buttons;
pub mod change;
pub mod cold;
mod deck;
mod field;
mod ghost;
mod mention;
mod pins;
mod question;
mod recall;

pub use field::{field, put_caret};
pub use mention::{DROP, offer, takes};

use crate::{
    app::{Order, Shown, View},
    aside::Aside,
    asks::answers,
    chip, choices,
    context::{self, shape::Seen},
    drafts::{Drafts, Instead, Written},
    files::{self},
    models::Picker,
    ongoing,
    panel::dropped,
    secret,
    sheet::{Look, press},
    spell::Spell,
    stopped,
    store::Request,
    suggest::Suggest,
    texts::{SEND, TASKS},
    theme::{Ground, LEADING_READING, RADIUS_BUBBLE, Theme, icon},
    voice::{self, Dictation},
    waiting::Wish,
};
use api::{QuestionId, TurnId, questions::Question};
use buttons::{DISC, given, more, round, send_wide};
use cold::Cold;
use egui::{Color32, Context, Event, ImeEvent, Key, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use field::{caret, hint, lit, reading, write};
use recall::Walk;
use std::{collections::HashSet, mem};

#[derive(Default)]
pub struct Composer {
    /// What is written and not sent yet, wherever it was written.
    pub drafts: Drafts,
    pub suggest: Suggest,
    /// A question beside the turn.
    pub aside: Option<Aside>,
    /// A key that an agent asked for, while the person writes it.
    pub secret: secret::Card,
    /// What the person says instead of typing it.
    pub voice: Option<Dictation>,
    /// Whether the model of the box in view hears.
    pub ear: voice::Ear,
    /// Those of other boxes that nothing understood yet.
    pub recordings: Vec<Dictation>,
    /// A message that waits to know whether the conversation is made short first.
    pub cold: Option<Cold>,
    /// Another model or account that waits for the same.
    pub change: Option<change::Change>,
    /// Those of other boxes that go once their conversation is made short.
    pub behind: Vec<Cold>,
    /// What is wrong in what is written.
    spell: Spell,
    /// What the agent was given, over the window.
    seen: Option<Seen>,
    picker: Picker,
    /// Where the box and what is over it begin.
    pub top: f32,
    /// The tasks of the agent are listed at the head of the box.
    tasks: bool,
    /// The options chosen for the question in view.
    picked: (Option<QuestionId>, Vec<String>),
    /// The question that the person folded.
    folded: Option<QuestionId>,
    walk: Option<Walk>,
    /// The turns whose suggested next message was put away.
    unwanted: HashSet<TurnId>,
    /// An input method is choosing letters.
    composing: bool,
    /// Whose text the box had the last time, and whether it was empty.
    had: Option<(Shown, bool)>,
    /// The keyboard was brought here by a key. The box has a ring until a person writes, presses or goes elsewhere.
    pub landed: bool,
    /// What the box and what is above it needed the last time: the conversation ends there.
    pub height: f32,
    /// The card of a call that waits is out of sight.
    pub away: bool,
    /// What is above it alone.
    over: f32,
}

/// The box of a new conversation has more air around it, and grows down.
fn tall(view: &View) -> bool {
    !matches!(view.shown, Shown::Thread(_))
}

/// Where the parts of the box are.
struct Places {
    rect: Rect,
    files: Rect,
    text: Rect,
    /// Where what a person says is read.
    heard: Pos2,
    /// The middle of the row under the text, and its two ends.
    middle: f32,
    left: f32,
    right: f32,
}

impl Composer {
    /// Whether nothing is written for what is in view.
    pub fn is_blank(&self, shown: Shown) -> bool {
        self.drafts.get(shown).is_none_or(Written::is_empty)
    }

    /// What is written on each machine stays there.
    pub fn trade(&mut self, other: &mut Self) {
        mem::swap(&mut self.drafts, &mut other.drafts);
        mem::swap(&mut self.secret, &mut other.secret);
        mem::swap(&mut self.aside, &mut other.aside);
        mem::swap(&mut self.voice, &mut other.voice);
        mem::swap(&mut self.recordings, &mut other.recordings);
        mem::swap(&mut self.cold, &mut other.cold);
        mem::swap(&mut self.behind, &mut other.behind);
    }

    /// The person goes elsewhere: what was over the box is over nothing.
    pub fn leave(&mut self) {
        // One whose compaction is under way goes behind it all the same.
        self.behind.extend(self.cold.take().filter(|cold| cold.compacts));
        (self.seen, self.change) = (None, None);
    }

    /// Writes something under what is written, for the person to send or to change.
    pub fn add(&mut self, ctx: &Context, shown: Shown, text: &str) {
        let written = self.drafts.of(shown);
        written.text.truncate(written.text.trim_end().len());
        written.text += &format!("{}{text}", if written.text.is_empty() { "" } else { "\n\n" });
        written.typed(ctx.input(|input| input.time));
        put_caret(ctx, written.text.chars().count());
        ctx.memory_mut(|memory| memory.request_focus(field()));
    }

    /// Picks an option, or lets go of it. A card with a button for each answer sends it at once.
    pub fn pick(&mut self, asked: &Question, option: String) -> Option<Order> {
        if !deck::is_plain(asked) {
            return Some(answers::option(asked, option));
        }
        if self.picked.0 != Some(asked.id) {
            self.picked = (Some(asked.id), Vec::new());
        }
        let is_new = !self.picked.1.contains(&option);
        self.picked.1.retain(|known| asked.multiple && *known != option);
        self.picked.1.extend(is_new.then_some(option));
        None
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) {
        let View { set, store, shown, .. } = *view;
        let theme = set.theme;
        let asked = store.open.as_ref().filter(|open| Shown::Thread(open.thread) == shown);
        let asked = asked.and_then(|open| store.request(open.thread));
        let question = asked.and_then(Request::question);
        if self.picked.0 != question.map(|asked| asked.id) {
            self.picked = (question.map(|asked| asked.id), Vec::new());
        }
        if let Some(tall) = stopped::show(ui, view, area, orders) {
            return self.takes(ui, area.bottom() - tall, area.bottom());
        }
        given(ui, orders);
        if let Some(project) = shown.draft().flatten() {
            let default = store.project(project).is_some_and(|project| project.worktree_default == Some(true));
            self.drafts.of(shown).worktree.get_or_insert(default);
        }
        self.drafts.of(shown).private = view.is_private();
        let folded = question.is_some_and(|asked| self.is_folded(asked));
        let deck = question.map(|asked| deck::card(view, asked, &self.picked.1, folded, area.width()));
        // What is written goes to the agent as a message while the question is folded.
        let asked = asked.filter(|_| !folded);
        let open = store.open.as_ref().filter(|open| Shown::Thread(open.thread) == shown);
        let ongoing::Head { sheet: deck, folds, list } = match (deck, open) {
            (Some(sheet), _) => ongoing::Head { sheet, ..Default::default() },
            (None, Some(open)) => ongoing::head(set, open, store.leaving, self.tasks, area.width()),
            (None, None) => Default::default(),
        };
        // Past its share of the window what is unfolded scrolls.
        let under = list.size.y.min(set.ctx.content_rect().height() * 0.3);
        let heard = self.spoken(shown).map(|voice| voice::Live::of(voice, set, area.width() - 30.0));
        let line = recall::line(set, self.drafts.get(shown), area.width());
        let intent = line.as_ref().map_or(0.0, |line| line.size().y + 6.0);
        // The box of a new conversation makes room for what waits over it.
        let down = if tall(view) { self.over } else { 0.0 };
        let area = area.translate(vec2(0.0, down));
        let head = deck.size.y + under + intent;
        let places = self.places(view, area, head, heard.as_ref().map_or(0.0, |heard| heard.tall));
        let rect = places.rect;
        let above = self.above(ui, view, rect, orders);
        self.over = above;
        self.takes(ui, rect.top() - above, rect.bottom());

        let dropping = ui.input(|input| !input.raw.hovered_files.is_empty()) || dropped(ui, rect, orders);
        let aimed = mention::aimed(ui, view, rect, orders);
        let edge = match (dropping || aimed == Some(true), ui.memory(|memory| memory.has_focus(field()))) {
            (true, _) => theme.accent,
            (false, true) => theme.composer_focus,
            (false, false) if aimed.is_some() => theme.composer_focus,
            (false, false) => theme.edge,
        };
        ground(ui, theme, rect, edge);
        self.landed &= ui.memory(|memory| memory.has_focus(field())) && !ui.input(|input| input.pointer.any_pressed());
        if self.landed {
            let ring = Stroke::new(2.0, theme.accent);
            ui.painter().rect_stroke(rect, RADIUS_BUBBLE, ring, StrokeKind::Outside);
        }
        let folds = folds.map(|folds| folds.translate(rect.min.to_vec2()));
        if folds
            .is_some_and(|at| press(ui, field().with("tasks"), at, set.words.say(TASKS), Look::Bare, theme).clicked())
        {
            self.tasks = !self.tasks;
        }
        let deck_tall = deck.size.y;
        deck.draw(ui, field().with("deck"), rect.min, orders);
        question.into_iter().for_each(|asked| self.fold(ui, view, asked, (rect.min, rect.width())));
        if under > 0.0 {
            let room = Rect::from_min_size(rect.min + vec2(0.0, deck_tall), vec2(rect.width() - 4.0, under));
            above::unfolded(ui, list, room, orders);
        }
        if let Some(line) = line {
            let waited = matches!(self.drafts.of(shown).instead, Some(Instead::Waiting(..)));
            let at = rect.min + vec2(15.0, deck_tall + under + 10.0);
            if recall::intent(ui, set, line, at, rect.right() - 9.0, waited) {
                self.drafts.of(shown).let_go();
            }
        }
        files::show(ui, view, &mut self.drafts.of(shown).files, places.files, orders);
        pins::show(ui, view, &self.drafts.of(shown).points, places.files, orders);
        let entered = self.text(ui, view, asked, &places, orders);
        heard.into_iter().for_each(|heard| heard.draw(ui, places.heard));
        let (end, busy) = (pos2(places.right, places.middle), self.spoken(shown).is_some_and(Dictation::is_busy));
        let send = if busy { DISC } else { send_wide(view, asked, self.drafts.get(shown)) };
        let speak = voice::button(ui, view, (self.voice.as_ref(), &self.ear), end - vec2(send, 0.0), orders);
        self.row(ui, view, &places, speak - 8.0, orders);
        if busy {
            round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), false);
        } else {
            self.act(ui, view, asked, (end, entered), orders);
        }
        self.asks(ui, view, orders);
        self.seen.take_if(|seen| !seen.show(ui, view));
        let voice = self.voice.as_mut().filter(|voice| voice.is_of(shown));
        voice.into_iter().for_each(|voice| voice.show(ui, view, (rect, self.top), orders));
    }

    /// Lays the box out. A new conversation has more air around it, and its box grows down.
    fn places(&mut self, view: &View, area: Rect, deck: f32, heard: f32) -> Places {
        let tall = tall(view);
        let (pad, least, foot) = if tall { (vec2(21.0, 19.0), 2, 31.7) } else { (vec2(15.0, 13.0), 1, 24.0) };
        let width = area.width() - pad.x * 2.0;
        let written = self.drafts.of(view.shown);
        let files = files::height(view, &written.files, width) + pins::height(view, &written.points, width);
        let words = view.set.text(written.text.clone(), reading(view.set.theme.foreground), width);
        let lines = words.rows.len().max(least);
        let field = (lines as f32 * LEADING_READING).min(view.set.ctx.content_rect().height() * 0.4);
        let height = deck + pad.y + files + field + 2.6 + heard + foot * 2.0;
        let top = if tall { area.top() } else { area.bottom() - height };
        let rect = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height));
        let files = Rect::from_min_size(rect.min + vec2(pad.x, deck + pad.y), vec2(width, files));
        Places {
            rect,
            files,
            text: Rect::from_min_size(files.left_bottom(), vec2(width, field)),
            heard: pos2(rect.left() + 15.0, files.bottom() + field + 2.6),
            middle: rect.bottom() - foot,
            left: rect.left() + pad.x - 3.0,
            right: rect.right() - if tall { 16.0 } else { 9.0 },
        }
    }

    /// The text, and what the word being written can become. Says whether it is to be sent.
    fn text(
        &mut self,
        ui: &mut Ui,
        view: &View,
        asked: Option<&Request>,
        at: &Places,
        orders: &mut Vec<Order>,
    ) -> bool {
        let composed = self.composes(ui);
        let speaks = self.spoken(view.shown).is_some_and(Dictation::is_busy);
        let written = self.drafts.of(view.shown);
        // A person goes on from the end of what comes back.
        if !written.text.is_empty() && self.had != Some((view.shown, false)) {
            put_caret(ui.ctx(), written.text.chars().count());
        }
        written.points.follow(&written.text);
        let walks = !composed && self.recall(ui, view, orders);
        let ghost = self.offered(ui, view, asked);
        let written = self.drafts.of(view.shown);
        let before = written.text.clone();
        self.secret.catch(ui, view.shown);
        if let Some(caret) = self.secret.paste(ui, view, &mut written.text, orders) {
            put_caret(ui.ctx(), caret);
        }
        let writing = (&mut written.text, caret(ui.ctx()), !written.queued.is_empty());
        if walks {
            self.suggest.open = false;
        } else if let Some(caret) = self.suggest.show(ui, view, writing, at.rect, orders) {
            put_caret(ui.ctx(), caret);
        }
        let hint = if ghost.is_some() { String::new() } else { hint(view, asked, written.choice.as_ref()) };
        let tab = ghost.is_some() || self.suggest.open;
        // One that is held down was pressed for something else: it still sends, and stops nothing.
        let is_held = |event: &Event| matches!(event, Event::Key { key: Key::Enter, repeat: true, .. });
        let is_held = ui.input(|input| input.events.iter().any(is_held));
        let (entered, drawn) =
            write(ui, view.set, at.text, (&mut written.text, lit(view, &written.choice, &written.points), hint, tab));
        let entered = entered && !composed;
        if let Some(caret) = self.spell.show(ui, view, &drawn, &mut written.text, orders) {
            put_caret(ui.ctx(), caret);
        }
        if let Some(text) = ghost.filter(|_| written.text.is_empty()) {
            ghost::show(ui, view.set, &text, at.text);
        }
        if written.text != before {
            written.typed(ui.input(|input| input.time));
            self.landed = false;
        }
        self.had = Some((view.shown, written.text.is_empty()));
        let is_asked = asked.and_then(Request::question).is_some();
        if entered && !is_held && !is_asked && !speaks && written.is_empty() && !written.queued.is_empty() {
            orders.push(Order::Waiting(Wish::Now));
        }
        entered
    }

    /// Whether an input method was choosing letters. The Enter that ends that is not one that sends.
    fn composes(&mut self, ui: &Ui) -> bool {
        let mut composed = self.composing;
        ui.input(|input| {
            for event in &input.events {
                if let Event::Ime(event) = event {
                    self.composing = matches!(event, ImeEvent::Preedit { text, .. } if !text.is_empty());
                    composed |= self.composing;
                }
            }
        });
        composed
    }

    /// What goes with the prompt, what it runs on, and the room that is left.
    fn row(&mut self, ui: &mut Ui, view: &View, at: &Places, mut end: f32, orders: &mut Vec<Order>) {
        let top = at.rect.top();
        let plus = pos2(at.left + 15.0, at.middle);
        let written = self.drafts.of(view.shown);
        if let Some(sign) = more(ui, view, written, (plus, top), orders) {
            // A command begins a prompt; a file can be anywhere.
            let begins = written.text.is_empty() || written.text.ends_with(char::is_whitespace);
            written.text = match sign {
                "/" => format!("/{}", written.text),
                _ if begins => format!("{}{sign}", written.text),
                _ => format!("{} {sign}", written.text),
            };
            put_caret(ui.ctx(), if sign == "/" { 1 } else { written.text.chars().count() });
            ui.memory_mut(|memory| memory.request_focus(field()));
        }
        let thread = view.thread();
        if let Some(thread) = thread {
            let whole = at.rect.width();
            let room = end - at.left - 47.0 - chip::least(whole);
            let place = (pos2(end - 4.0, at.middle), top, (room - 4.0, whole));
            end = context::show(ui, view, thread, place, &mut self.seen, orders);
        }
        let choice = match thread {
            Some(thread) => Some(choices::of(thread)),
            None => self.drafts.of(view.shown).choice.clone().or_else(|| choices::first(view.store)),
        };
        if let Some(choice) = &choice {
            let from = pos2(at.left + 39.0, at.middle);
            let place = (from, (end - from.x - 8.0, at.rect.width()), top);
            choices::show(ui, view, choice, &mut self.picker, place, orders);
        }
    }
}

/// The box itself, on its shadow.
fn ground(ui: &Ui, theme: &Theme, rect: Rect, edge: Color32) {
    theme.lift(ui.painter(), rect, RADIUS_BUBBLE);
    ui.painter().add(theme.ground(ui.ctx(), Ground::Box, rect, RADIUS_BUBBLE));
    ui.painter().rect_stroke(rect, RADIUS_BUBBLE, Theme::hairline(edge), StrokeKind::Inside);
}
