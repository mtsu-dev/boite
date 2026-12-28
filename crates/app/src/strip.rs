//! A turn on screen: its wave, what it does or did in a few words, and the step somebody points at. One that others
//! followed is a sign of six marks and its words, until a click opens it.

mod paint;

use crate::{
    app::Order,
    motion::takes,
    sheet::{Setter, Sheet},
    steps::List,
    store::Message,
    team::Team,
    texts::Text,
    tool::{self, About},
    wave::{self, Bar, SIGN, TURN},
    work::{self, Course, Source, Work},
};
use api::{
    Time, TurnId,
    messages::{MessageState, Part, Role},
};
use egui::{Context, CursorIcon, EventFilter, Id, Key, Pos2, Rect, Sense, Ui, WidgetInfo, lerp, vec2};
use paint::left;
use std::time::Duration;

const WAVE: Text = Text("The work of this turn", "Le travail de ce tour");

/// The widest a wave is.
const WIDE: f32 = 520.0;
const LINE: f32 = 28.0;
/// Source the line of the wave to the one that says what goes on.
const NOW: f32 = LINE + 6.0;
const BELOW: f32 = 18.0;
/// How many seconds a new mark takes to come up, a wave to settle, and an old one to open.
const BORN: f64 = 0.3;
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
    pub course: Course,
    pub messages: Vec<&'a Message>,
    /// No other followed it: its whole wave shows.
    pub last: bool,
    /// The agent waits for the person.
    pub waits: bool,
    /// What it is at when it does nothing yet.
    pub phase: Option<&'static str>,
    /// Those it gave work to, as long as they show in its place.
    pub team: Option<&'a Team>,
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
    /// As it was drawn last.
    bars: Vec<Bar>,
    /// As it was while the turn went on, once it is over.
    before: Vec<Bar>,
    /// How many marks there were, and when the last one came.
    born: (usize, f64),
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
        let ended = self.known.2 && !live;
        self.known = known;
        self.work = Work::of(work::said(turn.parts(), turn.course.from), turn.course, now);
        let about = |from: &Option<Source>| {
            let part = from.and_then(|from| turn.part(from));
            part.map(|(parts, index)| tool::about(set.words, parts, index)).unwrap_or_default()
        };
        self.abouts = self.work.from.iter().map(about).collect();
        self.left = left(set, &self.work, &self.abouts);
        if ended {
            self.before = std::mem::take(&mut self.bars);
        }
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

    /// How far it is from the turn at work to the turn that is over.
    fn settling(&self, ctx: &Context, turn: &Turn) -> f32 {
        ctx.animate_bool_with_time(Id::unique(turn.id).with("over"), !self.work.live, takes(ctx, SETTLE))
    }

    pub fn height(&mut self, set: &Setter, turn: &Turn, width: f32) -> f32 {
        if self.work.marks.is_empty() {
            self.tall = 0.0;
            return 0.0;
        }
        let way = if self.before.is_empty() { 1.0 } else { eased(self.settling(set.ctx, turn)) };
        let line = if self.work.live { NOW + LINE } else { lerp(NOW + LINE..=LINE, way) };
        let steps = match self.open {
            Open::Folded | Open::Wave => 0.0,
            Open::Steps(step) => {
                self.list.open(set, turn, &self.work, step, width);
                self.list.height(self.work.steps.len()) + 8.0
            }
        };
        self.tall = line + steps + BELOW;
        self.tall
    }

    /// Whether the pointer scrolls its steps rather than the conversation.
    pub fn scroll(&mut self, pointer: Pos2, by: f32) -> bool {
        matches!(self.open, Open::Steps(_)) && self.list.scroll(self.work.steps.len(), pointer, by)
    }

    pub fn show(&mut self, on: &Stage, orders: &mut Vec<Order>) {
        if self.work.marks.is_empty() {
            return;
        }
        let Stage { ui, set, turn, at, width } = *on;
        let whole = turn.last || self.open != Open::Folded || self.work.live;
        let time = if turn.last { 0.0 } else { takes(set.ctx, UNFOLD) };
        let unfolded = eased(set.ctx.animate_bool_with_time(on.id().with("whole"), whole, time));
        let words = self.words(set, turn, width);
        let line = Rect::from_min_size(at, vec2(width, LINE));
        let over = ui.rect_contains_pointer(line);
        let sign = SIGN.pitch() * wave::FEW as f32;

        let (mut pointed, mut beside) = (None, sign);
        if whole {
            let room = width - words.size().x - 60.0;
            let most = wave::reach(self.work.seconds).min(WIDE).min(if room > 240.0 { room } else { width });
            self.lay(set.ctx, turn, most);
            beside = lerp(sign..=wave::width(&self.bars) + 8.0, unfolded);
            pointed = self.hold(on, orders);
            self.paint(on, pointed, over, unfolded);
        } else {
            let lit = set.ctx.animate_bool_with_time(on.id().with("lit"), over, takes(set.ctx, LIT));
            let look = wave::Look { lit, step: None, still: true };
            wave::paint(ui.painter(), set.theme, line, &wave::sign(&self.work.marks), look);
        }
        let from = if self.work.live { vec2(-8.0, NOW) } else { vec2(beside, 0.0) };
        self.chip(on, at + from, words, whole, orders);

        let below = at + vec2(0.0, if self.work.live { NOW + LINE } else { LINE } + 8.0);
        if matches!(self.open, Open::Steps(_)) {
            let hovered = self.list.show(&Stage { at: below, ..*on }, &self.work, &self.abouts, orders);
            let held = ui.memory(|memory| memory.has_focus(on.id()));
            self.pick = hovered.or(self.pick.filter(|_| held));
        }
        self.hushed = self.hushed.filter(|step| pointed == Some(*step));
        if let Some(step) = pointed.filter(|_| self.hushed.is_none()) {
            self.peek(&Stage { at: below, ..*on }, step);
        }
        if self.work.live {
            let into = (Time::now().0 - turn.course.from.0).rem_euclid(1000);
            set.ctx.request_repaint_after(Duration::from_millis(1000 - into as u64));
        }
    }

    /// Where the marks are now: on their way up while the turn goes, then settling, then still.
    fn lay(&mut self, ctx: &Context, turn: &Turn, most: f32) {
        let marks = &self.work.marks;
        if !self.work.live {
            self.bars = wave::settled(marks, most, TURN);
            let way = self.settling(ctx, turn);
            if way < 1.0 && !self.before.is_empty() {
                self.bars = wave::between(&self.before, &self.bars, eased(way));
            }
            return;
        }
        let now = ctx.input(|input| input.time);
        if marks.len() != self.born.0 {
            // One that was there before the window looked does not come up.
            self.born = (marks.len(), if self.bars.is_empty() { f64::MIN } else { now });
        }
        let grown = ((now - self.born.1) / BORN).min(1.0) as f32;
        self.bars = wave::live(marks, grown, most, TURN);
        if grown < 1.0 {
            ctx.request_repaint();
        }
    }

    /// The wave as something held: the pointer and the arrows go from one step to the next. Says which one.
    fn hold(&mut self, on: &Stage, orders: &mut Vec<Order>) -> Option<usize> {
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
        let under = held.hover_pos().and_then(|to| wave::at(&self.bars, to.x - at.x));
        let pointed = under.or(self.pick.filter(|_| held.has_focus()));
        if held.clicked() {
            self.hushed = pointed;
            let step = Open::Steps(pointed.and_then(|step| self.work.from[step]));
            orders.push(Order::Unfold(turn.id, if self.open == step { Open::Wave } else { step }));
        }
        pointed
    }
}

/// Fast at first, then slower: how everything here comes to its place.
fn eased(way: f32) -> f32 {
    1.0 - (1.0 - way).powi(4)
}
