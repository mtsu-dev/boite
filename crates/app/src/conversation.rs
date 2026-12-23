//! The conversation on screen. Only the messages in view are laid out: of the others it knows a height, measured the last
//! time or guessed.

mod bar;
mod place;

use crate::{
    app::Order,
    rail::{Rail, WIDE},
    runs::Fold,
    said::{self, Scene},
    score::Score,
    sheet::{Setter, Sheet},
    store::{Conversation, Message, Store},
    strip::{Open, Stage, Strip, Turn},
    team::{State, Team},
    theme::{COLUMN, FRAME_GAP},
    work::Course,
};
use api::{MessageId, ThreadId, TurnId, messages::Role, threads::Phase};
use egui::{Id, Key, Rect, Ui, pos2};
use place::{Place, arrange};
use std::collections::{HashMap, HashSet};

const BOTTOM: f32 = 27.0;
/// Older messages are asked for when the first known one is this near.
const NEAR: usize = 8;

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
    rail: Rail,
    /// The oldest message known when older ones were asked for.
    asked: Option<MessageId>,
    /// The message to show, once it is known.
    pub goal: Option<MessageId>,
    /// What everything was laid out for: the width, the density, light or dark, and the state of the font atlas.
    ground: (u32, u32, bool, u32),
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

/// What a message was laid out from: itself, what its turn did, how its team is, and whether it is the last one.
type Known = (u64, u64, u64, bool, bool);

impl Timeline {
    /// Opens a turn, or folds it.
    pub fn unfold(&mut self, turn: TurnId, open: Open) {
        self.strips.entry(turn).or_default().open = open;
        self.stay();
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
    fn renew(&mut self) {
        for laid in self.laid.values_mut() {
            laid.known = Known::default();
            laid.parts.refold();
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
        self.place = Place::End;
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
        let view = ui.max_rect();
        let width = (view.width() - 2.0 * WIDE - 8.0).min(COLUMN);
        if self.thread != Some(open.thread) {
            let score = self.score.as_ref().map(|_| Score::default());
            let (atlas, wave, goal) = (self.atlas, self.wave, self.goal);
            *self = Self { thread: Some(open.thread), atlas, wave, score, goal, ..Self::default() };
        }
        let ground = (width.to_bits(), ui.pixels_per_point().to_bits(), ui.visuals().dark_mode, self.atlas);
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
        let team = open.team.as_ref().filter(|team| !team.members.is_empty());
        let score = team.filter(|team| self.score.is_some() && scored(open, team));
        let team = team.filter(|_| score.is_none());
        let scene = Scene { set, store, open, width, parent, folds: &folds, wave: self.wave, team };
        let shown = Shown { scene, score, phase, tail: said::tail(&scene, phase) };
        let count = open.messages.len() + 1;
        let moved = self.moved(ui, view);
        let mut place = self.place;
        let seen = arrange(&mut place, moved, count, view.height(), |item| self.height(&shown, item));
        self.place = place;
        self.first = seen.first().copied().unwrap_or_default();

        let left = view.center().x - width / 2.0;
        for (item, top) in &seen {
            self.draw(ui, &shown, *item, pos2(left, view.top() + top), orders);
        }
        self.folds = folds;
        self.forget(open, &seen);
        self.bar(ui, view, open, &seen);
        self.jump(ui, set, view);
        if left - view.left() > WIDE
            && let Some(prompt) = self.rail.show(ui, set, view, open, self.reads(open), orders)
        {
            self.place = Place::At(prompt, 0.0);
        }
        if let (Some(before), Some((first, _))) = (open.before, seen.first())
            && *first < NEAR
            && self.asked != Some(before)
        {
            self.asked = Some(before);
            orders.push(Order::Older(open.thread, before));
        }
        // What is laid out points into the atlas of glyphs, which egui empties at the next frame once it is this full.
        if ui.fonts(|fonts| fonts.font_atlas_fill_ratio()) > 0.8 {
            self.atlas += 1;
        }
    }

    /// Goes to the message that is looked for, through the older ones when it is among them.
    fn reach(&mut self, open: &Conversation, orders: &mut Vec<Order>) {
        let Some(goal) = self.goal else { return };
        if let Some(item) = open.messages.iter().position(|message| message.head.id == goal) {
            (self.goal, self.place) = (None, Place::At(item, FRAME_GAP));
        } else if let Some(before) = open.before {
            if self.asked != Some(before) {
                self.asked = Some(before);
                orders.push(Order::Older(open.thread, before));
            }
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
        let page = view.height() - 60.0;
        ui.input(|input| {
            let keys = input.num_presses(Key::PageUp) as f32 - input.num_presses(Key::PageDown) as f32;
            let (over, by) = (input.pointer.hover_pos().filter(|at| view.contains(*at)), input.smooth_scroll_delta.y);
            let taken = over.is_some_and(|at| self.strips.values_mut().any(|strip| strip.scroll(at, by)));
            keys * page + if over.is_some() && !taken { by } else { 0.0 }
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
        let known = (message.revision, done, team, last, scene.parent.is_some());
        if laid.known != known || laid.sheet.is_none() {
            laid.lead = said::lead(scene, item);
            laid.sheet = Some(said::lay(scene, message, &mut laid.parts));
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

/// What a frame shows, and what it is laid out from.
struct Shown<'a> {
    scene: Scene<'a>,
    /// The team that shows as its score, and not as a card.
    score: Option<&'a Team>,
    /// What the agent is at when it does nothing yet.
    phase: Option<&'static str>,
    tail: Sheet,
}

impl<'a> Shown<'a> {
    /// The turn whose wave stands over an item: over the first of its answers, or at the end while it has none.
    fn turn(&self, item: usize) -> Option<Turn<'a>> {
        let open = self.scene.open;
        if self.score.is_none() && !self.scene.wave {
            return None;
        }
        let answers = |message: &&Message| message.head.role != Role::User;
        let id = match open.messages.get(item) {
            Some(message) => message.head.turn_id,
            None => open.running()?.id,
        };
        let messages: Vec<_> = open.messages.iter().filter(|message| message.head.turn_id == id).collect();
        if messages.iter().copied().find(answers).map(|first| first.head.id)
            != open.messages.get(item).map(|at| at.head.id)
        {
            return None;
        }
        let course = match open.turns.iter().find(|turn| turn.id == id) {
            Some(turn) => Course::of(turn.status, turn.started_at.unwrap_or(turn.queued_at), turn.finished_at),
            // A page of older messages comes without its turns.
            None => Course::of_messages(&messages)?,
        };
        let last = open.messages.last().is_none_or(|last| last.head.turn_id == id) || course.to.is_none();
        let team = self.score.filter(|team| team.turn == id);
        if team.is_none() && !self.scene.wave {
            return None;
        }
        Some(Turn { id, course, messages, last, waits: open.waits(), phase: self.phase, team })
    }
}

/// Whether a team is worth its score: nothing was asked since, or some of it is not done.
fn scored(open: &Conversation, team: &Team) -> bool {
    let last = open.messages.last().is_none_or(|last| last.head.turn_id == team.turn);
    last || team.count(State::Done) < team.members.len()
}
