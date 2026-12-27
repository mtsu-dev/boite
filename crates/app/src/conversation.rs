//! The conversation on screen. Only the messages in view are laid out: of the others it knows a height, measured the last
//! time or guessed.

mod bar;
mod marks;
mod opening;
mod place;
mod shown;
mod unread;

use crate::{
    app::Order,
    edits,
    rail::{Rail, WIDE},
    runs::Fold,
    said::{self, Scene, Shape},
    score::Score,
    sheet::{Setter, Sheet, ring},
    store::{Conversation, Store},
    strip::{Open, Stage, Strip},
    texts::Text,
    theme::{FRAME_GAP, Theme},
    tool,
};
use api::{MessageId, ThreadId, TurnId, threads::Phase};
use egui::{EventFilter, Id, Key, Rect, Role::Label, Sense, Ui, WidgetInfo, pos2, vec2};
use marks::Marks;
use place::{Place, arrange};
use shown::{Shown, scored};
use std::collections::{HashMap, HashSet};
use unread::Unread;

const LAST: Text = Text("Latest message", "Dernier message");
const BOTTOM: f32 = 27.0;
/// How far an arrow goes.
const STEP: f32 = 40.0;
/// Older messages are asked for when the first known one is this near.
const NEAR: usize = 8;

pub use marks::Reading;

/// What has the keyboard when it comes to what was said.
pub fn landing() -> Id {
    Id::unique("last message")
}

#[derive(Default)]
pub struct Timeline {
    thread: Option<ThreadId>,
    place: Place,
    /// The first item in view, and where it was drawn.
    first: (usize, f32),
    laid: HashMap<MessageId, Laid>,
    /// What was done in each turn.
    strips: HashMap<TurnId, Strip>,
    /// Whether each turn has its wave, and a team its score. What was done is on the lines of the answer otherwise.
    pub wave: bool,
    pub score: Option<Score>,
    folds: HashSet<Fold>,
    /// How each message folds with others, and what that was read from.
    shapes: (u64, Vec<Shape>),
    rail: Rail,
    /// The oldest message known when older ones were asked for.
    asked: Option<MessageId>,
    /// They did not come: they are asked for again once the person does something for it.
    missed: bool,
    /// Whether what waits for the person is out of sight.
    pub away: bool,
    /// How far a page in an answer was scrolled past its end: the pointer over it is not ours.
    pushed: f32,
    /// The words that a person looks for in it.
    marks: Marks,
    /// The conversation that was not there the last time, and since when.
    waits: Option<(ThreadId, f64)>,
    unread: Unread,
    /// The messages whose turn had all of its changes asked for, and what was done by then.
    whole: HashMap<MessageId, u64>,
    /// The message to show, once it is known.
    pub goal: Option<MessageId>,
    /// What everything was laid out for: the width, the density, the palette, the language, and the state of the font atlas.
    ground: (u32, u32, (u64, usize), u32),
    atlas: u32,
}

#[derive(Default)]
struct Laid {
    known: Known,
    /// With the wave of its turn.
    height: f32,
    lead: Sheet,
    /// Gone once it is far from the screen: the height stays.
    sheet: Option<Sheet>,
    parts: said::Laid,
}

/// What a message was laid out from: itself, what its turn did, how its team is, whether it is the last one, whether its
/// conversation has a parent, how it folds with others, and whether nobody read from there on.
type Known = (u64, u64, u64, bool, bool, Shape, bool);

impl Timeline {
    /// Opens a turn, or folds it.
    pub fn unfold(&mut self, turn: TurnId, open: Open) {
        self.strips.entry(turn).or_default().open = open;
        self.stay();
    }

    /// Scrolls it further at the next frame.
    pub fn push(&mut self, by: f32) {
        self.pushed += by;
    }

    /// Opens something, or closes it.
    pub fn fold(&mut self, fold: Fold) {
        if !self.folds.remove(&fold) {
            self.folds.insert(fold);
        }
        if let Fold::Output(step) = fold {
            self.strips.values_mut().for_each(|strip| strip.fold(step));
        }
        self.renew();
        self.stay();
    }

    /// Lays everything out again: not what was said, but what was done.
    pub fn renew(&mut self) {
        for laid in self.laid.values_mut() {
            laid.known = Known::default();
            laid.parts.refold();
        }
    }

    /// The person goes to another machine, where a conversation can have the same id.
    pub const fn leave(&mut self) {
        self.thread = None;
    }

    /// Lays everything out again for a person who reads it otherwise now.
    pub fn reread(&mut self) {
        self.folds.retain(|fold| !matches!(fold, Fold::Step(_) | Fold::Diff(_)));
        self.laid.values_mut().for_each(|laid| (laid.known, laid.parts) = <_>::default());
    }

    /// Asks for what the turns in view changed, which is open: a page may only have light copies of it.
    fn unfolded(&mut self, open: &Conversation, seen: &[(usize, f32)], orders: &mut Vec<Order>) {
        for message in seen.iter().filter_map(|(item, _)| open.messages.get(*item)) {
            if self.whole.insert(message.head.id, message.done) != Some(message.done) {
                let steps = edits::changers(open, Fold::Diff(message.head.turn_id)).into_iter();
                orders.extend(
                    steps.filter(|step| open.part(step.0, step.1).is_some_and(tool::is_light)).map(Order::Whole),
                );
            }
        }
    }

    /// Shows a turn as its wave, and a team as its score, or no longer does.
    pub fn try_out(&mut self, wave: bool, score: bool) {
        self.wave = wave;
        self.score = score.then(Score::default);
        self.strips.clear();
        self.renew();
    }

    /// What is in view keeps its place while something under it opens.
    fn stay(&mut self) {
        self.place = Place::At(self.first.0, self.first.1);
    }

    pub fn go_to_end(&mut self) {
        (self.place, self.unread.first) = (Place::End, None);
    }

    /// Older messages came before the known ones: the person stays where they are.
    pub fn shifted(&mut self, by: usize) {
        if let Place::At(item, _) = &mut self.place {
            *item += by;
        }
        // What was the first message no longer is, and is laid out for it.
        self.laid.values_mut().for_each(|laid| laid.known = Known::default());
    }

    pub fn show(&mut self, ui: &mut Ui, set: &Setter, store: &Store, orders: &mut Vec<Order>) {
        let Some(open) = &store.open else { return };
        self.waits = None;
        let view = ui.max_rect();
        let width = (view.width() - 2.0 * WIDE - 8.0).min(Theme::column(ui.ctx()));
        if self.thread != Some(open.thread) {
            let score = self.score.as_ref().map(|_| Score::default());
            let (atlas, wave, goal) = (self.atlas, self.wave, self.goal);
            let unread = std::mem::take(&mut self.unread);
            *self = Self { thread: Some(open.thread), atlas, wave, score, goal, unread, ..Self::default() };
        }
        let ground = (width.to_bits(), ui.pixels_per_point().to_bits(), set.number(), self.atlas);
        if self.ground != ground {
            self.ground = ground;
            self.laid.values_mut().for_each(|laid| (laid.known, laid.parts) = <_>::default());
            self.strips.values_mut().for_each(Strip::forget);
        }

        self.reach(open, orders);

        let phase = store.thread(open.thread).and_then(|thread| thread.progress.as_ref());
        let phase = phase.and_then(|progress| match progress.phase {
            Phase::Starting | Phase::Compacting | Phase::Retrying => set.words.phase(progress.phase),
            Phase::Thinking | Phase::Tool | Phase::Waiting | Phase::Working => None,
        });
        let parent = store.thread(open.thread).filter(|_| self.score.is_some());
        let parent = parent.and_then(|thread| store.thread(thread.parent_thread_id?));
        // They are lent for as long as it takes to draw.
        let folds = std::mem::take(&mut self.folds);
        self.shape(open, &folds);
        let team = open.team.as_ref().filter(|team| !team.members.is_empty());
        let score = team.filter(|team| self.score.is_some() && scored(open, team));
        let team = team.filter(|_| score.is_none());
        let (folded, unread) = (&folds, self.unread.first);
        let scene =
            Scene { set, store, open, width, parent, folds: folded, wave: self.wave, team, failed: None, unread };
        let shown = Shown { scene, score, phase, tail: said::tail(&scene, phase) };
        let count = open.messages.len() + 1;
        let moved = self.moved(ui, view);
        self.turn_to(&shown, view.height());
        let was = self.place;
        let mut place = was;
        let seen = arrange(&mut place, moved, count, view.height(), |item| self.height(&shown, item));
        self.place = place;
        self.saw(&seen);
        if store.reading.diffs && !self.wave {
            self.unfolded(open, &seen, orders);
        }
        if self.read(open, &seen, moved, was) {
            ui.ctx().request_repaint();
        }
        self.first = seen.first().copied().unwrap_or_default();
        // It is under the last message.
        self.away = seen.last().is_none_or(|(item, top)| item + 1 < count || top + 40.0 > view.height());

        let left = view.center().x - width / 2.0;
        for (item, top) in &seen {
            self.draw(ui, &shown, *item, pos2(left, view.top() + top), orders);
        }
        self.folds = folds;
        self.held(ui, set, open, &seen, Rect::from_x_y_ranges(left..=left + width, view.y_range()));
        self.forget(open, &seen);
        self.bar(ui, view, open, &seen);
        self.jump(ui, set, view, open);
        if left - view.left() > WIDE
            && let Some(prompt) = self.rail.show(ui, set, view, open, self.reads(open), orders)
        {
            self.place = Place::At(prompt, 0.0);
        }
        if moved != 0.0 {
            self.retry();
        }
        if seen.first().is_some_and(|(first, _)| *first < NEAR) {
            self.further(open, orders);
        }
        // What is laid out points into the atlas of glyphs, which egui empties at the next frame once it is this full.
        if ui.fonts(|fonts| fonts.font_atlas_fill_ratio()) > 0.8 {
            self.atlas += 1;
        }
    }

    /// The last message, with a ring, while it has the keyboard.
    fn held(&self, ui: &Ui, set: &Setter, open: &Conversation, seen: &[(usize, f32)], view: Rect) {
        let id = landing();
        if !ui.memory(|memory| memory.has_focus(id)) {
            return;
        }
        let last = open.messages.len().saturating_sub(1);
        let top = seen.iter().find(|(item, _)| *item == last).map(|(_, top)| view.top() + top);
        let tall = open.messages.last().and_then(|last| self.laid.get(&last.head.id)).map_or(0.0, |laid| laid.height);
        // It keeps the keyboard when it is out of sight.
        let place = view.with_min_y(top.unwrap_or(view.bottom())).with_max_y(top.unwrap_or(view.bottom()) + tall);
        let held = ui.interact(place, id, Sense::focusable_noninteractive());
        held.widget_info(|| WidgetInfo::labeled(Label, true, set.words.say(LAST)));
        let vertical_arrows = true;
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, EventFilter { vertical_arrows, ..<_>::default() }));
        if top.is_some() {
            ring(ui, place.expand2(vec2(8.0, 4.0)), set.theme);
        }
    }

    /// Reads how the messages fold, when more was said than words.
    fn shape(&mut self, open: &Conversation, folds: &HashSet<Fold>) {
        let done = open.messages.iter().map(|message| message.done).max().unwrap_or_default();
        let ended = open.turns.iter().filter(|turn| turn.finished_at.is_some()).count() as u64;
        let known = [open.messages.len() as u64, done, ended, folds.len() as u64].into_iter();
        let known = known.fold(u64::from(self.wave), |all, one| all.wrapping_mul(0x0100_0000_01b3) ^ one);
        if self.shapes.0 != known || self.shapes.1.len() != open.messages.len() {
            self.shapes =
                (known, if self.wave { vec![Shape::Whole; open.messages.len()] } else { said::shapes(open, folds) });
        }
    }

    /// Goes to the message that is looked for, through the older ones when it is among them.
    fn reach(&mut self, open: &Conversation, orders: &mut Vec<Order>) {
        let Some(goal) = self.goal else { return };
        if let Some(item) = open.item(goal) {
            (self.goal, self.place) = (None, Place::At(item, FRAME_GAP));
            if !self.wave {
                self.folds.extend(said::over(open, item));
            }
        } else if open.before.is_some() {
            self.retry();
            self.further(open, orders);
        } else if !open.messages.is_empty() {
            self.goal = None;
        }
    }

    fn draw(&mut self, ui: &Ui, shown: &Shown, item: usize, mut at: egui::Pos2, orders: &mut Vec<Order>) {
        let Shown { scene: Scene { set, open, width, .. }, tail, .. } = shown;
        let laid = open.messages.get(item).and_then(|message| Some((message, self.laid.get(&message.head.id)?)));
        if let Some((message, laid)) = laid {
            laid.lead.draw(ui, Id::unique(message.head.id).with("lead"), at, orders);
            at.y += laid.lead.size.y;
            let over = shown.turn(item).and_then(|turn| self.strips.get(&turn.id));
            at.y += over.map_or(0.0, |strip| strip.tall);
            if let Some(sheet) = &laid.sheet {
                sheet.draw(ui, Id::unique(message.head.id), at, orders);
                self.mark(ui, set.theme, message.head.id, sheet, at);
            }
            at.y -= over.map_or(0.0, |strip| strip.tall);
        }
        if let Some(turn) = shown.turn(item) {
            let strip = self.strips.entry(turn.id).or_default();
            let stage = Stage { ui, set, turn: &turn, at, width: *width };
            match self.score.as_mut().zip(turn.team).filter(|_| strip.open == Open::Folded) {
                Some((score, team)) => score.fold(&stage, &strip.work.steps, team, orders),
                None => strip.show(&stage, orders),
            }
            at.y += strip.tall;
        }
        if laid.is_none() {
            tail.draw(ui, ui.scope_id().with("tail"), at, orders);
        }
    }

    /// The item a person reads: the one at the top, or the last one at the end.
    fn reads(&self, open: &Conversation) -> usize {
        if self.place == Place::End { open.messages.len() } else { self.first.0 }
    }

    /// How far a person scrolled since the last frame.
    fn moved(&mut self, ui: &Ui, view: Rect) -> f32 {
        let (page, pushed) = (view.height() - 60.0, std::mem::take(&mut self.pushed));
        let held = if ui.memory(|memory| memory.has_focus(landing())) { STEP } else { 0.0 };
        ui.input(|input| {
            let keys = input.num_presses(Key::PageUp) as f32 - input.num_presses(Key::PageDown) as f32;
            let lines = input.num_presses(Key::ArrowUp) as f32 - input.num_presses(Key::ArrowDown) as f32;
            let (over, by) = (input.pointer.hover_pos().filter(|at| view.contains(*at)), input.smooth_scroll_delta.y);
            let taken = over.is_some_and(|at| self.strips.values_mut().any(|strip| strip.scroll(at, by)));
            pushed + keys * page + lines * held + if over.is_some() && !taken { by } else { 0.0 }
        })
    }

    fn height(&mut self, shown: &Shown, item: usize) -> f32 {
        let scene = &shown.scene;
        let mut height = 0.0;
        if let Some(turn) = shown.turn(item) {
            let strip = self.strips.entry(turn.id).or_default();
            strip.read(scene.set, &turn);
            height += match self.score.as_mut().zip(turn.team).filter(|_| strip.open == Open::Folded) {
                Some((score, team)) => {
                    strip.tall = score.height(team);
                    strip.tall
                }
                None => strip.height(scene.set, &turn, scene.width),
            };
        }
        let Some(message) = scene.open.messages.get(item) else {
            return height + shown.tail.size.y + BOTTOM;
        };
        let id = message.head.id;
        let laid = self.laid.entry(id).or_default();
        let of_turn = scene.open.messages.iter().filter(|other| other.head.turn_id == message.head.turn_id);
        let done = of_turn.map(|message| message.done).max().unwrap_or_default();
        let team = scene.team.map_or(0, |team| team.revision + 1);
        let last = item + 1 == scene.open.messages.len();
        let shape = self.shapes.1.get(item).copied().unwrap_or_default();
        let known = (message.revision, done, team, last, scene.parent.is_some(), shape, scene.unread == Some(id));
        if laid.known != known || laid.sheet.is_none() {
            laid.lead = said::lead(scene, item);
            laid.sheet = Some(said::lay(scene, item, shape, &mut laid.parts));
            laid.known = known;
        }
        laid.height = height + laid.lead.size.y + laid.sheet.as_ref().map_or(0.0, |sheet| sheet.size.y);
        laid.height
    }

    /// Keeps the sheets around the screen, for a small move to cost nothing.
    fn forget(&mut self, open: &Conversation, seen: &[(usize, f32)]) {
        if self.laid.values().filter(|laid| laid.sheet.is_some()).count() < seen.len() + 24 {
            return;
        }
        let near: HashSet<MessageId> =
            seen.iter().filter_map(|(item, _)| Some(open.messages.get(*item)?.head.id)).collect();
        for (_, laid) in self.laid.iter_mut().filter(|(id, _)| !near.contains(id)) {
            (laid.sheet, laid.parts) = <_>::default();
        }
        let turns: HashSet<_> =
            seen.iter().filter_map(|(item, _)| Some(open.messages.get(*item)?.head.turn_id)).collect();
        self.strips.iter_mut().filter(|(id, _)| !turns.contains(id)).for_each(|(_, strip)| strip.forget());
    }
}
