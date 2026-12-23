//! A turn on screen: its wave, what it does or did in a few words, and the step somebody points at. One that others
//! followed is a sign of six marks and its words, until a click opens it.

use crate::{
    app::Order,
    diff,
    sheet::{Look, Setter, Sheet, meta, press},
    steps::List,
    store::Message,
    team::Team,
    texts::{STOPPED, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, Theme, icon},
    tool::{self, About},
    wave::{self, Bar, End, Kind, SIGN, TURN},
    work::{self, Course, Source, Work},
};
use api::{
    Time, TurnId,
    messages::{MessageState, Part, Role},
    steps::Deed,
};
use egui::{
    Align2, Color32, Context, CursorIcon, EventFilter, Galley, Id, Key, LayerId, Pos2, Rect, Sense, StrokeKind, Ui,
    WidgetInfo, lerp, pos2, text::LayoutJob, vec2,
};
use std::{sync::Arc, time::Duration};

const ANSWERING: Text = Text("Answering", "Répond");
const STEPS: Text = Text("Show the steps", "Voir les étapes");
const UNFOLD_WAVE: Text = Text("Show the wave of this turn", "Voir l'onde de ce tour");
const FOLD: Text = Text("Fold", "Replier");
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
        ctx.animate_bool_with_time(Id::unique(turn.id).with("over"), !self.work.live, SETTLE)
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
        let time = if turn.last { 0.0 } else { UNFOLD };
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
            let lit = set.ctx.animate_bool_with_time(on.id().with("lit"), over, LIT);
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

    fn place(&self, at: Pos2) -> Rect {
        Rect::from_min_size(at, vec2(wave::width(&self.bars), LINE))
    }

    fn paint(&self, on: &Stage, pointed: Option<usize>, over: bool, unfolded: f32) {
        let (theme, painter, place) = (on.set.theme, on.ui.painter(), self.place(on.at));
        let own = match self.open {
            Open::Steps(Some(from)) => self.work.from.iter().position(|known| *known == Some(from)),
            Open::Steps(None) | Open::Folded | Open::Wave => None,
        };
        let step = pointed.or(self.pick).or(own);
        if let Some((from, to)) = step.and_then(|step| wave::span(&self.bars, step)) {
            let across = place.left() + from - 3.0..=place.left() + to + 3.0;
            painter.rect_filled(Rect::from_x_y_ranges(across, place.y_range().expand(4.0)), 5, theme.active);
        }
        let works = self.work.live && !on.turn.waits;
        let lit = on.set.ctx.animate_bool_with_time(on.id().with("lit"), works || over || pointed.is_some(), LIT);
        let still = !self.work.live && self.settling(on.set.ctx, on.turn) >= 1.0;
        let shown = place.with_max_x(place.left() + (place.width() + 2.0) * unfolded);
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(shown));
        wave::paint(&painter, theme, place, &self.bars, wave::Look { lit, step, still });
    }

    /// What it does now, or what it left, and for how long.
    fn words(&self, set: &Setter, turn: &Turn, width: f32) -> Arc<Galley> {
        let theme = set.theme;
        let text = |ink| Theme::text(Face::Text, TEXT_BODY, ink);
        let mut job = LayoutJob::default();
        let mut seconds = self.work.seconds;
        let Some(now) = self.work.now().filter(|_| self.work.live) else {
            job.append(&self.left, 0.0, text(theme.foreground));
            job.append(&set.words.lasted(seconds), 12.0, text(theme.suggestion));
            return set.job(job);
        };
        let (step, about) = (&self.work.steps[now], &self.abouts[now]);
        let thinks = step.kind == Kind::Think;
        let does = match turn.phase.filter(|_| about.name.is_empty()) {
            _ if thinks && turn.answers() => set.words.say(ANSWERING),
            Some(phase) if thinks => phase,
            _ => set.words.verb(step.kind, about.deed, false),
        };
        job.append(does, 0.0, text(theme.foreground));
        if step.kind == Kind::Wait {
            seconds = step.seconds;
        } else if !about.name.is_empty() {
            let ink = if thinks { theme.suggestion } else { theme.foreground };
            let name = if about.code { Theme::text(Face::Mono, diff::CODE, ink) } else { text(ink) };
            // Cut before how long it takes, which stays.
            let short = set.line(&about.name, name.clone(), width - 220.0);
            let short: String = short.rows.iter().flat_map(|row| row.glyphs.iter().map(|glyph| glyph.chr)).collect();
            job.append(&short, 8.0, name);
        }
        job.append(&set.words.lasted(seconds), 12.0, text(theme.suggestion));
        set.job(job)
    }

    /// The words of the turn, which open it a little more each time and then fold it.
    fn chip(&self, on: &Stage, at: Pos2, words: Arc<Galley>, whole: bool, orders: &mut Vec<Order>) {
        let Stage { ui, set, .. } = *on;
        let (next, name, icon) = match (self.open, whole) {
            (Open::Folded, false) => (Open::Wave, set.words.say(UNFOLD_WAVE), icon::CHEVRON_DOWN),
            (Open::Folded | Open::Wave, _) => (Open::Steps(None), set.words.say(STEPS), icon::CHEVRON_DOWN),
            (Open::Steps(_), _) => (Open::Folded, set.words.say(FOLD), icon::CHEVRON_UP),
        };
        let chip = Rect::from_min_size(at, vec2(words.size().x + 40.0, LINE));
        let pressed =
            press(ui, on.id().with("chip"), chip, &format!("{}, {name}", words.text()), Look::Bare, set.theme);
        let chevron = set.icon(icon, 14.0, set.theme.suggestion);
        let right = chip.right() - 6.0 - chevron.size().x;
        for (left, galley) in [(at.x + 8.0, words), (right, chevron)] {
            let top = chip.center().y - galley.size().y / 2.0;
            ui.painter().galley(pos2(left, top), galley, Color32::PLACEHOLDER);
        }
        if pressed.clicked() {
            orders.push(Order::Unfold(on.turn.id, next));
        }
        pressed.on_hover_text(name);
    }

    /// The card of the step somebody points at, over what is below.
    fn peek(&mut self, on: &Stage, step: usize) {
        let Stage { set, at, width, .. } = *on;
        if self.card.as_ref().is_none_or(|(known, _)| *known != step) {
            self.card = Some((step, self.moment(set, step, width.min(460.0))));
        }
        let Some((_, card)) = &self.card else { return };
        let (from, to) = wave::span(&self.bars, step).unwrap_or_default();
        let left = ((from + to - card.size.x) / 2.0).clamp(0.0, (width - card.size.x).max(0.0)).round();
        let rect = Rect::from_min_size(at + vec2(left, 0.0), card.size);
        let painter = set.ctx.layer_painter(LayerId::new(egui::Order::Tooltip, Id::unique("moment")));
        painter.add(set.theme.shadow().as_shape(rect, RADIUS_LG));
        painter.rect(rect, RADIUS_LG, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
        card.paint(&painter, rect.min);
    }

    fn moment(&self, set: &Setter, index: usize, most: f32) -> Sheet {
        let (theme, step, about) = (set.theme, &self.work.steps[index], &self.abouts[index]);
        let cut = step.end == End::Failed && self.work.from[index].is_none();
        let verb =
            if cut { set.words.say(STOPPED) } else { set.words.verb(step.kind, about.deed, step.end != End::Open) };
        let ink = if about.code { theme.suggestion } else { theme.foreground };
        let verb = set.line(verb, Theme::text(Face::Text, TEXT_BODY, ink), most);
        let right = match about.changed {
            (0, 0) => meta(set, set.words.since(step.start), theme.suggestion),
            changed => diff::tally(set, changed),
        };
        let mut head = verb.size().x + right.size().x + 50.0;
        let mut card = Sheet::default();
        if about.code {
            let mono = Theme::text(Face::Mono, diff::CODE, theme.foreground);
            let name = set.line(&about.name, mono, most - head - 10.0);
            head += name.size().x + 10.0;
            card.mark(Align2::LEFT_CENTER, pos2(23.0 + verb.size().x, 21.0), name);
        }
        card.mark(Align2::LEFT_CENTER, pos2(13.0, 21.0), verb);

        let said = if about.code { &about.detail } else { &about.name };
        if !said.is_empty() {
            let said = set.text(said, Theme::text(Face::Text, TEXT_BODY, theme.muted), most - 26.0);
            card.text(pos2(13.0, 38.0), said);
        }
        card.size.x = head.max(card.size.x + 13.0).clamp(240.0, most);
        card.mark(Align2::RIGHT_CENTER, pos2(card.size.x - 13.0, 21.0), right);
        card.size.y = (card.size.y + 10.0).max(42.0);
        card
    }
}

/// What a turn left: the files it changed, else those it read, else how many commands it ran.
fn left(set: &Setter, work: &Work, abouts: &[About]) -> String {
    let of =
        |kind: Kind| work.steps.iter().zip(abouts).filter(move |(step, _)| step.kind == kind).map(|(_, about)| about);
    let files = |kind: Kind| {
        let mut names: Vec<_> =
            of(kind).filter(|about| about.deed != Some(Deed::Search)).map(|about| &*about.name).collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    };
    let counts = [
        (Deed::Edit, files(Kind::Edit)),
        (Deed::Read, files(Kind::Read)),
        (Deed::Command, of(Kind::Run).filter(|about| about.code).count()),
    ];
    let left = counts.into_iter().find(|(_, count)| *count > 0);
    left.map_or_else(|| set.words.verb(Kind::Think, None, true).into(), |(deed, count)| set.words.deeds(deed, count))
}

/// Fast at first, then slower: how everything here comes to its place.
fn eased(way: f32) -> f32 {
    1.0 - (1.0 - way).powi(4)
}
