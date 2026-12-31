//! A turn on screen, at its end: its wave, under it what it does or did in a few words, and the step somebody points at.
//! One that others followed is a sign of six marks beside its words, until a click opens it.

mod paint;

use crate::{
    app::Order,
    motion::takes,
    said,
    sheet::{Setter, Sheet},
    steps::List,
    store::Message,
    texts::Text,
    tool::{self, About},
    wave::{self, FEW, Flow, SIGN, TURN, eased},
    work::{self, Course, Source, Work},
};
use api::{
    Time, TurnId,
    messages::{MessageState, Part, Role},
    turns::TurnStatus,
};
use egui::{Context, CursorIcon, EventFilter, Id, Key, Pos2, Rect, Sense, Ui, WidgetInfo, lerp, vec2};
use paint::left;
use std::time::Duration;

const WAVE: Text = Text("The work of this turn", "Le travail de ce tour");

/// The widest a wave is.
const WIDE: f32 = 520.0;
const LINE: f32 = 28.0;
/// From the line of the wave to the one that says what goes on.
const NOW: f32 = LINE + 6.0;
/// How many tools stand at the end of the line of a wave, and what is free before them.
const TOOLS: f32 = 4.0;
const APART: f32 = 12.0;
/// How many seconds a new mark takes to come up, a wave to go two by two, and an old one to open.
const BORN: f32 = 0.3;
const SETTLE: f32 = 0.45;
const UNFOLD: f32 = 0.26;
const LIT: f32 = 0.2;

/// How much of a turn a person opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Open {
    #[default]
    Folded,
    Wave,
    /// Every step on its line, and the card of one of them.
    Steps(Option<Source>),
}

/// What a turn is drawn from.
pub struct Turn<'a> {
    pub id: TurnId,
    pub status: TurnStatus,
    pub course: Course,
    pub messages: Vec<&'a Message>,
    /// No other followed it: its whole wave shows.
    pub last: bool,
    /// The agent waits for the person.
    pub waits: bool,
    /// What it is at when it does nothing yet.
    pub phase: Option<&'static str>,
}

#[derive(Default)]
pub struct Strip {
    pub open: Open,
    /// How high it is.
    pub tall: f32,
    /// The state of the turn its work was read from.
    known: (u64, i64, bool),
    pub work: Work,
    abouts: Vec<About>,
    /// What it left, in words.
    left: String,
    /// The wave, as it is drawn.
    wave: Flow,
    /// How many marks are in one of it, and in which width.
    size: (usize, f32),
    pick: Option<usize>,
    /// The step that was just opened: its card leaves until somebody points at another.
    hushed: Option<usize>,
    list: List,
    card: Option<(usize, Sheet)>,
}

/// Where a turn is drawn.
#[derive(Clone, Copy)]
pub struct Stage<'a> {
    pub ui: &'a Ui,
    pub set: &'a Setter<'a>,
    pub turn: &'a Turn<'a>,
    pub at: Pos2,
    pub width: f32,
}

impl Stage<'_> {
    pub fn id(&self) -> Id {
        Id::unique(self.turn.id)
    }
}

impl<'a> Turn<'a> {
    pub fn part(&self, (message, index): Source) -> Option<(&'a [Part], usize)> {
        let message = self.messages.iter().find(|known| known.head.id == message)?;
        Some((&message.parts, index))
    }

    fn parts(&self) -> impl Iterator<Item = (Source, &'a Part)> {
        let done = self.messages.iter().filter(|message| message.head.role == Role::Assistant);
        done.flat_map(|message| message.parts.iter().enumerate().map(|(index, part)| ((message.head.id, index), part)))
    }

    /// Whether the words of its answer come right now.
    fn answers(&self) -> bool {
        let last = self.messages.last().filter(|last| last.head.state == MessageState::Streaming);
        last.is_some_and(|last| matches!(last.parts.last(), Some(Part::Text(_))))
    }
}

impl Strip {
    /// Follows what the turn did since the last time.
    pub fn read(&mut self, set: &Setter, turn: &Turn) {
        let now = Time::now();
        let live = turn.course.to.is_none();
        let revision = turn.messages.iter().map(|message| message.done).max().unwrap_or_default();
        let known = (revision, if live { (now.0 - turn.course.from.0) / 1000 } else { 0 }, live);
        if self.known == known {
            return;
        }
        self.known = known;
        self.work = Work::of(work::said(turn.parts(), turn.course.from), turn.course, now);
        let about = |from: &Option<Source>| {
            let part = from.and_then(|from| turn.part(from));
            part.map(|(parts, index)| tool::about(set.words, parts, index)).unwrap_or_default()
        };
        self.abouts = self.work.from.iter().map(about).collect();
        self.left = left(set, &self.work, &self.abouts);
        self.forget();
    }

    /// Lets go of what was laid out.
    pub fn forget(&mut self) {
        self.card = None;
        self.list.forget();
    }

    /// Shows all of what a card cut, or cuts it again.
    pub fn fold(&mut self, step: Source) {
        if !self.list.all.remove(&step) {
            self.list.all.insert(step);
        }
        self.list.forget();
    }

    /// Whether its whole wave shows, over its words, and not a sign beside them.
    fn is_whole(&self, turn: &Turn) -> bool {
        turn.last || self.work.live || self.open != Open::Folded
    }

    /// How far it is from the sign to the wave.
    fn unfolded(&self, ctx: &Context, turn: &Turn) -> f32 {
        let time = if turn.last || self.work.live { 0.0 } else { takes(ctx, UNFOLD) };
        eased(ctx.animate_bool_with_time(Id::unique(turn.id).with("whole"), self.is_whole(turn), time))
    }

    /// The middle of its first line, and that of the second when it has one.
    pub fn lines(&self, turn: &Turn) -> (f32, Option<f32>) {
        (LINE / 2.0, self.is_whole(turn).then_some(NOW + LINE / 2.0))
    }

    pub fn height(&mut self, set: &Setter, turn: &Turn, width: f32) -> f32 {
        let line = LINE + NOW * self.unfolded(set.ctx, turn);
        let steps = match self.open {
            Open::Folded | Open::Wave => 0.0,
            Open::Steps(step) => {
                self.list.open(set, turn, &self.work, step, width);
                self.list.height(self.work.steps.len()) + 8.0
            }
        };
        self.tall = line + steps;
        self.tall
    }

    /// Whether the pointer scrolls its steps rather than the conversation.
    pub fn scroll(&mut self, pointer: Pos2, by: f32) -> bool {
        matches!(self.open, Open::Steps(_)) && self.list.scroll(self.work.steps.len(), pointer, by)
    }

    pub fn show(&mut self, on: &Stage, orders: &mut Vec<Order>) {
        let Stage { ui, set, turn, at, width } = *on;
        let (whole, unfolded) = (self.is_whole(turn), self.unfolded(set.ctx, turn));
        let words = self.words(set, turn, width);
        let line = Rect::from_min_size(at, vec2(width, LINE));
        let over = ui.rect_contains_pointer(line);

        let (mut pointed, mut x) = (None, None);
        if whole {
            self.lay(set.ctx, width, width - said::step(set) * TOOLS - APART);
            (pointed, x) = self.hold(on, orders);
            self.paint(on, pointed, over, unfolded);
        } else {
            let lit = set.ctx.animate_bool_with_time(on.id().with("lit"), over, takes(set.ctx, LIT));
            let look = wave::Look { lit, step: None, still: true };
            let scale = SIGN.on(ui.pixels_per_point());
            wave::paint(ui.painter(), set.theme, line, &wave::sign(&self.work.marks, scale), look);
        }
        // Beside the sign, and under the wave.
        let from = vec2(lerp(SIGN.pitch() * FEW as f32..=-8.0, unfolded), NOW * unfolded);
        self.chip(on, at + from, words, whole, orders);

        let below = at + vec2(0.0, LINE + from.y + 8.0);
        if matches!(self.open, Open::Steps(_)) {
            let hovered = self.list.show(&Stage { at: below, ..*on }, &self.work, &self.abouts, orders);
            let held = ui.memory(|memory| memory.has_focus(on.id()));
            self.pick = hovered.or(self.pick.filter(|_| held));
        }
        self.hushed = self.hushed.filter(|step| pointed == Some(*step));
        if let Some(step) = pointed.filter(|_| self.hushed.is_none()) {
            self.peek(on, (step, x), below.y);
        }
        if self.work.live {
            let into = (Time::now().0 - turn.course.from.0).rem_euclid(1000);
            set.ctx.request_repaint_after(Duration::from_millis(1000 - into as u64));
        }
    }

    /// Where the marks go: as they come, and all at once in a window of another size.
    fn lay(&mut self, ctx: &Context, width: f32, most: f32) {
        let (scale, most) = (TURN.on(ctx.pixels_per_point()), most.min(WIDE));
        let (was, room) = self.size;
        let known = room == width;
        let (size, bars) = wave::row(&self.work.marks, if known { was } else { 1 }, most, scale);
        self.size = (size, width);
        let time = if size == was { BORN } else { SETTLE };
        self.wave.go(ctx, bars, if known { takes(ctx, time) } else { 0.0 });
    }

    /// The wave as something held: the pointer and the arrows go from one step to the next. Says which one, and where the
    /// pointer is.
    fn hold(&mut self, on: &Stage, orders: &mut Vec<Order>) -> (Option<usize>, Option<f32>) {
        let Stage { ui, set, turn, at, .. } = *on;
        let held = ui.interact(self.place(at), on.id(), Sense::click());
        let step = self.pick.and_then(|step| self.abouts.get(step)).map(|about| about.name.clone());
        held.widget_info(|| WidgetInfo {
            current_text_value: step.clone(),
            ..WidgetInfo::labeled(egui::Role::Slider, true, set.words.say(WAVE))
        });
        if held.hovered() {
            ui.set_cursor_icon(CursorIcon::PointingHand);
        }
        if held.has_focus() {
            let filter = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(on.id(), filter));
            let pressed = |key| ui.input(|input| input.num_presses(key)) as isize;
            let by = pressed(Key::ArrowRight) - pressed(Key::ArrowLeft);
            if by != 0 {
                let last = self.work.steps.len() - 1;
                self.pick = Some(
                    self.pick.map_or(if by < 0 { last } else { 0 }, |step| step.saturating_add_signed(by).min(last)),
                );
            }
        }
        let x = held.hover_pos().map(|to| to.x - at.x);
        let under = x.and_then(|x| wave::at(self.wave.bars(), x));
        let pointed = under.or(self.pick.filter(|_| held.has_focus()));
        // A mark that is on its way out may be of a step that is no more.
        let pointed = pointed.filter(|step| *step < self.work.steps.len());
        if held.clicked() {
            self.hushed = pointed;
            let step = Open::Steps(pointed.and_then(|step| self.work.from[step]));
            orders.push(Order::Unfold(turn.id, if self.open == step { Open::Wave } else { step }));
        }
        (pointed, x)
    }
}
