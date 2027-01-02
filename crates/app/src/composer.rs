//! The box a person writes in: the text, the files that go with it, and the row under them.

mod above;
mod act;
mod asked;
mod buttons;
pub mod change;
pub mod cold;
mod deck;
mod field;
mod ghost;
mod mention;
mod pictured;
mod pins;
mod pressed;
mod question;
mod recall;

pub use deck::is_plain;
#[cfg(afar)]
pub use field::both;
pub use field::{caret, field, put_caret};
pub use mention::{DROP, offer, takes};

use crate::{
    app::{Order, Seat, Shown, View},
    aside::Aside,
    asks::{self, answers},
    chip, choices,
    context::{self, shape::Seen},
    cut,
    drafts::{Drafts, Instead, Written},
    files::{self},
    models::Picker,
    motion, ongoing, over,
    panel::dropped,
    phone, secret,
    sending::Late,
    sheet::{Look, press},
    spell::Spell,
    stopped,
    store::{Request, Store},
    suggest::Suggest,
    texts::{SEND, TASKS},
    theme::{Ground, LEADING_READING, RADIUS_BUBBLE, Theme, icon, pad},
    voice::{self, Dictation},
    waiting::Wish,
};
use api::{ThreadId, TurnId, questions::Question};
use asked::{Asked, Hand};
use buttons::{disc, given, more, round, send_wide};
use cold::Cold;
use egui::{Color32, Context, Event, ImeEvent, Key, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use field::{hint, lit, reading, write};
use pictured::Clip;
use pressed::Pressed;
use recall::Walk;
use std::{collections::HashSet, mem};
use web_time::{Duration, Instant};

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
    /// That of a machine that is not in front, while a frame is drawn: the person still speaks to it.
    pub guest: Option<(Seat, Dictation)>,
    /// Whether the model of the box in view hears.
    pub ear: voice::Ear,
    /// Something takes all of the window, and the box is under it.
    pub is_under: bool,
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
    asked: Asked,
    /// Where the card of a question was the last time.
    card: Option<Rect>,
    walk: Option<Walk>,
    /// Given ones that are still being read for their files.
    pub folders: usize,
    /// What the clock of the window says since when.
    pub drawn: Option<(f64, Instant)>,
    /// What the core went away before.
    pub late: Vec<Late>,
    /// When a core that is there is asked for them again.
    pub later: Option<f64>,
    /// The window goes: the files are given as they are.
    pub leaves: bool,
    /// The prompts that go once their files are with the core.
    pressed: Vec<Pressed>,
    /// Whose box is in view.
    pub viewed: Option<Shown>,
    /// What was copied out of a box with its pictures.
    clip: Option<Clip>,
    /// The file whose name the pointer is over.
    lit: Option<u64>,
    /// The turns whose suggested next message was put away.
    unwanted: HashSet<TurnId>,
    /// An input method is choosing letters.
    pub(crate) composing: bool,
    /// Whose text the box had the last time, and whether it was empty.
    had: Option<(Shown, bool)>,
    /// The keyboard was brought here by a key. The box has a ring until a person writes, presses or goes elsewhere.
    pub landed: bool,
    /// The keyboard comes here once the box is in view: what lies over it takes a frame to go.
    pub called: bool,
    /// Another key asks for what Enter does.
    pub enters: bool,
    /// What the box and what is above it needed the last time: the conversation ends there.
    pub height: f32,
    /// The card of a call that waits is out of sight.
    pub away: bool,
    /// The cards of those at work are in view, and say how they are.
    pub told: bool,
    /// Those at work are listed over the line that counts them.
    crew: bool,
    /// What is above it alone.
    over: f32,
    /// It was written in with the keyboard of a phone in the last frame. The click that sends takes the keyboard from it
    /// before it is laid out.
    wrote: bool,
    /// The frame in which something was last sent with the keyboard of a phone. The person goes on writing.
    sent: Option<u64>,
}

/// The box of a new conversation has more air around it, and grows down, until its first prompt is sent. On a phone it
/// stays at the foot.
fn tall(view: &View) -> bool {
    !matches!(view.shown, Shown::Thread(_)) && view.store.going.is_empty() && !phone::is_on(view.set.ctx)
}

/// Where the parts of the box are.
struct Places {
    rect: Rect,
    files: Rect,
    text: Rect,
    /// Where what a person says is read.
    heard: Pos2,
    /// The middle of the row under the text, and where it begins.
    middle: f32,
    left: f32,
    /// Where the button that sends ends.
    end: Pos2,
    /// The middle of the line that says how much context is left, when it has one of its own.
    ring: Option<f32>,
    finger: bool,
    /// It has the text alone, over a keyboard that takes a part of the screen.
    writes: bool,
}

impl Composer {
    /// Whether nothing is written for what is in view.
    pub fn is_blank(&self, shown: Shown) -> bool {
        self.drafts.get(shown).is_none_or(Written::is_empty)
    }

    /// What is written on each machine stays there.
    pub fn trade(&mut self, other: &mut Self) {
        mem::swap(&mut self.drafts, &mut other.drafts);
        mem::swap(&mut self.folders, &mut other.folders);
        mem::swap(&mut self.late, &mut other.late);
        mem::swap(&mut self.later, &mut other.later);
        mem::swap(&mut self.pressed, &mut other.pressed);
        mem::swap(&mut self.viewed, &mut other.viewed);
        mem::swap(&mut self.asked, &mut other.asked);
        mem::swap(&mut self.secret, &mut other.secret);
        mem::swap(&mut self.aside, &mut other.aside);
        mem::swap(&mut self.voice, &mut other.voice);
        mem::swap(&mut self.recordings, &mut other.recordings);
        mem::swap(&mut self.cold, &mut other.cold);
        mem::swap(&mut self.behind, &mut other.behind);
        // Its pictures are with the core they were copied from.
        mem::swap(&mut self.clip, &mut other.clip);
    }

    /// The person goes elsewhere: what was over the box is over nothing.
    pub fn leave(&mut self) {
        // One whose compaction is under way goes behind it all the same.
        self.behind.extend(self.cold.take().filter(|cold| cold.compacts));
        (self.seen, self.change, self.crew) = (None, None, false);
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
        if !is_plain(asked) {
            return Some(answers::options(asked, vec![option]));
        }
        self.asked.pick(asked.id, option, asked.multiple);
        None
    }

    /// Sees what waits in the conversation in view. One that came while the person wrote has the box once they are done.
    fn sees(&mut self, ui: &Ui, store: &Store, thread: ThreadId) {
        let points = self.card.take().is_some_and(|card| ui.rect_contains_pointer(card));
        let written = self.drafts.get(Shown::Thread(thread));
        // What was written before this window began is not here yet: what it is for is not known either.
        if store.connected && !written.is_some_and(Written::is_heard) {
            return;
        }
        let rest = written.map_or(0.0, |written| written.rest(ui.input(|input| input.time)));
        let began = written.and_then(Written::began);
        let written = written.is_some_and(|written| !written.is_empty());
        let hand = Hand { written, writes: written || rest > 0.0, began, points };
        if self.asked.follow(store, thread, hand) && rest > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(rest));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) {
        let View { set, store, shown, .. } = *view;
        let theme = set.theme;
        let thread = store.open.as_ref().map(|open| open.thread).filter(|thread| Shown::Thread(*thread) == shown);
        let enters = self.enters;
        if mem::take(&mut self.called) {
            ui.memory_mut(|memory| memory.request_focus(field()));
        }
        if let Some(thread) = thread {
            self.sees(ui, store, thread);
        }
        let over = thread.and_then(|thread| self.over(store, thread));
        // What is written answers this, or goes to the agent as a message.
        let asked = thread.and_then(|thread| self.asked(store, thread));
        if let Some(tall) = stopped::show(ui, view, area, orders) {
            #[cfg(target_os = "android")]
            crate::browser::handed(|handed| handed.misses((view.seat, shown)));
            return self.takes(ui, area.bottom() - tall, area.bottom());
        }
        #[cfg(target_os = "android")]
        buttons::handed(ui, view, orders);
        given(ui, orders);
        if let Some(project) = shown.draft().flatten() {
            let default = store.project(project).is_some_and(|project| project.worktree_default == Some(true));
            self.drafts.of(shown).worktree.get_or_insert(default);
        }
        self.drafts.of(shown).private = view.is_private();
        let answers = asked.and_then(Request::question).is_some();
        let (mut pager, mut body) = (0.0, None);
        let card = thread.zip(over).and_then(|(thread, over)| Some((thread, over, over.question()?)));
        let deck = card.map(|(thread, over, question)| {
            let mut sheet = asked::pager(set, store, (thread, over), area.width());
            pager = sheet.size.y;
            let replaces = self.drafts.get(shown).is_some_and(|written| written.instead.is_some());
            let picked = self.asked.picked(question.id);
            let state = deck::State { picked, folded: self.is_folded(thread), answers, replaces };
            let (card, under) = deck::card(view, question, &state, area.width());
            sheet.place(&card, vec2(0.0, pager));
            body = under;
            sheet
        });
        let open = store.open.as_ref().filter(|open| Shown::Thread(open.thread) == shown);
        let ongoing::Head { sheet: deck, folds, list } = match (deck, open) {
            (Some(sheet), _) => ongoing::Head { sheet, ..Default::default() },
            (None, Some(open)) => ongoing::head(set, open, store.leaving, self.tasks, area.width()),
            (None, None) => Default::default(),
        };
        // Past its share of the window what is unfolded scrolls.
        let under = list.size.y.min(set.ctx.content_rect().height() * 0.3);
        let heard = self.spoken(shown).and_then(|voice| voice::Wrong::of(voice, set, area.width() - 2.0 * pad::IN));
        let line = recall::line(set, self.drafts.get(shown), area.width());
        let intent = line.as_ref().map_or(0.0, |line| line.size().y + 6.0);
        // The box of a new conversation makes room for what waits over it.
        let down = if tall(view) { self.over } else { 0.0 };
        let area = area.translate(vec2(0.0, down));
        let chip = self.suggested(view, asked).filter(|_| ghost::has_line(ui.ctx()));
        let intent = intent + chip.as_ref().map_or(0.0, |_| ghost::TALL);
        let head = deck.size.y + under + intent;
        let busy = self.spoken(shown).is_some_and(Dictation::is_busy);
        let send = if busy { disc(ui.ctx()) } else { send_wide(view, asked, self.drafts.get(shown)) };
        let heard_tall = heard.as_ref().map_or(0.0, |heard| heard.tall);
        let places = self.places(view, area, (head, heard_tall), send);
        self.wrote = places.writes;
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
        let edge = motion::tint(ui.ctx(), field().with("edge"), edge, motion::SLIDE);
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
        let from = rect.min + vec2(0.0, pager);
        if let Some((thread, _, question)) = card {
            self.card = Some(rect.with_max_y(rect.top() + deck_tall));
            if let Some(asks::Body { sheet, room }) = body {
                let room = room.translate(from.to_vec2());
                if above::unfolded(ui, &format!("body {}", question.id), &sheet, room, orders) {
                    cut::foot(ui, room, theme.seen(ui.ctx(), Ground::Box, room.left_bottom()));
                }
            }
            // Over what is scrolled, which begins beside it.
            self.fold(ui, view, (thread, question, answers), (from, rect.width()));
        }
        if under > 0.0 {
            let room = Rect::from_min_size(rect.min + vec2(0.0, deck_tall), vec2(rect.width() - 4.0, under));
            above::unfolded(ui, "list", &list, room, orders);
        }
        if let Some(line) = line {
            let waited = matches!(self.drafts.of(shown).instead, Some(Instead::Waiting(..)));
            let at = rect.min + vec2(pad::IN, deck_tall + under + 10.0);
            if recall::intent(ui, set, line, at, rect.right() - 12.0, waited) {
                self.drafts.of(shown).let_go();
            }
        }
        if let Some(chip) = chip {
            self.chip(ui, view, chip, rect.with_min_y(rect.top() + deck_tall + under));
        }
        let Written { files, unfolded, .. } = self.drafts.of(shown);
        orders.extend(files::show(ui, view, (files, unfolded), places.files, self.lit));
        pins::show(ui, view, &self.drafts.of(shown).points, places.files, orders);
        let entered = self.text(ui, view, asked, &places, orders);
        self.viewed = Some(shown);
        heard.into_iter().for_each(|heard| heard.draw(ui, places.heard));
        let end = places.end;
        let speak = voice::button(ui, view, (self.voice.as_ref(), &self.ear), end - vec2(send, 0.0), orders);
        let end_of_row = if places.finger { rect.right() - 8.0 } else { speak - 8.0 };
        if !places.writes {
            self.row(ui, view, &places, end_of_row, orders);
        }
        if busy {
            round(ui, set, end, icon::ARROW_UP, set.words.say(SEND), false);
        } else {
            let asks = orders.len();
            self.act(ui, view, asked, (end, entered || enters), orders);
            if places.writes && orders.len() > asks {
                self.sent = Some(ui.ctx().cumulative_frame_nr());
            }
        }
        self.asks(ui, view, orders);
        self.seen.take_if(|seen| !seen.show(ui, view));
        let top = self.top;
        if let Some((seat, voice)) = self.pill(view) {
            view.on(seat, orders, |view, orders| voice.show(ui, view, (rect, top), orders));
        }
    }

    /// The dictation whose pill shows here, unless it is over all of the window, and the machine it is of: one that was
    /// begun in another box or on another machine too.
    fn pill(&mut self, view: &View) -> Option<(Seat, &mut Dictation)> {
        if self.is_under {
            return None;
        }
        self.out(view.seat, |voice| voice.is_of(view.shown))
    }

    /// The one that goes where the person goes, or that this is true of. What another machine lends comes first.
    fn out(&mut self, here: Seat, or: impl FnOnce(&Dictation) -> bool) -> Option<(Seat, &mut Dictation)> {
        let guest = self.guest.as_mut().map(|(seat, voice)| (*seat, voice));
        let own = self.voice.as_mut().filter(|voice| voice.is_out() || or(voice)).map(|voice| (here, voice));
        guest.or(own)
    }

    /// What still shows of it where something covers the box: a person sees that they are heard.
    pub fn covered(&mut self, ui: &Ui, view: &View, cover: Rect, orders: &mut Vec<Order>) {
        if let Some((seat, voice)) = self.pill(view) {
            view.on(seat, orders, |view, orders| voice.over(ui, view, cover, orders));
        }
    }

    /// The same where there is no box, or where it is under what takes all of the window.
    pub fn aloft(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        if let Some((seat, voice)) = self.out(view.seat, |_| false).filter(|(_, voice)| !voice.is_drawn(ui.ctx())) {
            view.on(seat, orders, |view, orders| voice.aloft(ui, view, orders));
        }
    }

    /// Has the box keep the keyboard of a phone in the frame that sends. Whatever looks at the box after a click elsewhere
    /// takes it, and a second pass of that frame does so again with nothing left to send: this is said last.
    pub fn stays(&self, ctx: &Context) {
        if self.sent == Some(ctx.cumulative_frame_nr()) {
            ctx.memory_mut(|memory| memory.request_focus(field()));
        }
    }

    /// Lays the box out. A new conversation has more air around it, and its box grows down.
    fn places(&mut self, view: &View, area: Rect, (deck, heard): (f32, f32), send: f32) -> Places {
        let (tall, finger) = (tall(view), phone::is_on(view.set.ctx));
        if finger {
            return self.under_a_finger(view, area, (deck, heard), send);
        }
        let (pad, least, foot) = if tall { (vec2(21.0, 19.0), 2, 31.7) } else { (vec2(pad::IN, 16.0), 1, 28.0) };
        let width = area.width() - pad.x * 2.0;
        let written = self.drafts.of(view.shown);
        let files = files::height(&written.files, width, written.unfolded) + pins::height(view, &written.points, width);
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
            heard: pos2(rect.left() + pad.x, files.bottom() + field + 2.6),
            middle: rect.bottom() - foot,
            left: rect.left() + pad.x - 7.0,
            end: pos2(rect.right() - if tall { 16.0 } else { 12.0 }, rect.bottom() - foot),
            ring: None,
            finger,
            writes: false,
        }
    }

    /// The same on a phone: what sends stands at the end of the text, on its last line, and the row has the whole width
    /// for its words. How much context is left goes under it.
    fn under_a_finger(&mut self, view: &View, area: Rect, (deck, heard): (f32, f32), send: f32) -> Places {
        let (pad, tools) = (vec2(pad::IN, 14.0), send + 48.0);
        let width = area.width() - pad.x * 2.0;
        let written = self.drafts.of(view.shown);
        let files = files::height(&written.files, width, written.unfolded) + pins::height(view, &written.points, width);
        let words = view.set.text(written.text.clone(), reading(view.set.theme.foreground), width - tools);
        let least = if matches!(view.shown, Shown::Thread(_)) || over::is_typed() { 1 } else { 2 };
        let lines = words.rows.len().max(least) as f32;
        let field = (lines * LEADING_READING).min(view.set.ctx.content_rect().height() * 0.4);
        let is_told = view.thread().is_some_and(|thread| context::is_shown(view, thread));
        // While a person writes, the keyboard leaves room for the words alone.
        let had = self.wrote && view.set.ctx.input(|input| input.pointer.any_click());
        let writes = over::is_typed() && (had || view.set.ctx.memory(|memory| memory.has_focus(field::field())));
        let is_told = is_told && !writes;
        let under = if writes { 14.0 } else { 69.0 };
        let height = deck + pad.y + files + field + heard + under + if is_told { 52.0 } else { 0.0 };
        let rect = Rect::from_min_size(pos2(area.left(), area.bottom() - height), vec2(area.width(), height));
        let files = Rect::from_min_size(rect.min + vec2(pad.x, deck + pad.y), vec2(width, files));
        let text = Rect::from_min_size(files.left_bottom(), vec2(width - tools, field));
        let middle = text.bottom() + heard + 39.0;
        Places {
            rect,
            files,
            text,
            heard: pos2(rect.left() + pad.x, text.bottom() + 10.0),
            middle,
            left: rect.left() + pad.x - 7.0,
            end: pos2(rect.right() - 6.0, text.bottom() - LEADING_READING / 2.0 + 4.0),
            ring: is_told.then_some(middle + 50.0),
            finger: true,
            writes,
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
        // All boxes are one field: an undo would bring in what was written in another one.
        if self.had.is_some_and(|(shown, _)| shown != view.shown) {
            field::undo_to(ui.ctx(), None);
        }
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
        self.clips(ui, view.shown);
        let written = self.drafts.of(view.shown);
        let points = lit(view, &written.choice, &written.points).with(written.pictures());
        let typed = (caret(ui.ctx()), written.text.clone());
        let (entered, drawn) =
            write(ui, view.set, at.text, (((view.seat, view.shown), &mut written.text), points, hint, (tab, speaks)));
        self.wholes(ui.ctx(), view.shown, typed);
        orders.extend(self.points(ui, view.set.theme, view.shown, &drawn));
        let written = self.drafts.of(view.shown);
        let entered = entered && !composed;
        if let Some(caret) = self.spell.show(ui, view, &drawn, &mut written.text, orders) {
            put_caret(ui.ctx(), caret);
        }
        if let Some(text) = ghost.filter(|_| written.text.is_empty() && !ghost::has_line(ui.ctx())) {
            ghost::show(ui, view.set, &text, at.text);
        }
        if written.text != before {
            written.typed(ui.input(|input| input.time));
            self.landed = false;
        }
        self.had = Some((view.shown, written.text.is_empty()));
        let is_asked = asked.and_then(Request::question).is_some();
        // While the agent waits for the person, what they picked goes, and what they wrote comes after.
        let now = entered && !is_held && !is_asked && !speaks && written.is_empty() && act::goes_now(view, written);
        orders.extend(now.then_some(Order::Waiting(Wish::Now)));
        entered && !now && !(is_held && written.is_empty())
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
        let plus = pos2(at.left + 15.0, at.middle);
        let written = self.drafts.of(view.shown);
        if let Some(sign) = more(ui, view, written, plus, orders) {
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
            if let Some(under) = at.ring {
                let place = (pos2(at.rect.right() - 12.0, under), (whole - 24.0, whole));
                context::show(ui, view, thread, place, &mut self.seen, orders);
            } else if !at.finger {
                let room = end - at.left - 47.0 - chip::least(whole);
                let place = (pos2(end - 4.0, at.middle), (room - 4.0, whole));
                end = context::show(ui, view, thread, place, &mut self.seen, orders);
            }
        }
        let choice = match thread {
            Some(thread) => Some(choices::of(thread)),
            None => self.drafts.of(view.shown).choice.clone().or_else(|| choices::first(view.store)),
        };
        if let Some(choice) = &choice {
            let from = pos2(at.left + 39.0, at.middle);
            let place = (from, (end - from.x - 8.0, at.rect.width()));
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
